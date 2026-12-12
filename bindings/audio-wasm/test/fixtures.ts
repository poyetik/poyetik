// Shared test data. What the repository holds in files is read from them, never retyped:
// the built engine module, every case of the conformance corpus with its patch and native
// reference hash, and the shared test matrix. What no file holds is built here: small
// patches, and hand-made modules that break the engine interface in one way each.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { parseCase } from "@poyetik/oracle/inputs";
import { DEFAULT_ENGINE_BLOCK, type EngineBlock } from "../ts/blocks.ts";
import { DEFAULT_LIMITER, DETECTORS, RAW_OUTPUT, RENDER_FORMATS, type Detector, type LimiterSettings, type Output, type ProtectedOutput, type RenderFormat } from "../ts/engine.ts";

/**
 * The directory `name` of the repository, holding `file`, found by walking up from this
 * file: the tests also run from a copy of the package (mutation testing sandbox), deeper
 * in the repository.
 */
function repositoryDirectory(name: string, file: string): URL {
  for (let directory = new URL("../", import.meta.url); directory.pathname !== "/"; directory = new URL("../", directory)) {
    const candidate = new URL(`${name}/`, directory);
    if (existsSync(new URL(file, candidate))) {
      return candidate;
    }
  }
  throw new Error(`${name}/${file} not found`);
}

/** The specifications directory (spec/), resolved once when the fixtures load. */
export const SPEC = repositoryDirectory("spec", "benchmark-thresholds.json");

/** The conformance corpus directory, resolved once when the fixtures load. */
const CONFORMANCE = repositoryDirectory("conformance", "references.json");

/** The built engine module (`pnpm build` writes it). */
export function wasmBytes(): ArrayBuffer {
  const file = readFileSync(new URL("../dist/engine.wasm", import.meta.url));
  return file.buffer.slice(file.byteOffset, file.byteOffset + file.byteLength);
}

/** The bytes of the engine module built for an engine block of `frames` frames (`dist/engine-<frames>.wasm`). */
export function wasmBytesOf(frames: EngineBlock): ArrayBuffer {
  const file = readFileSync(new URL(`../dist/engine-${String(frames)}.wasm`, import.meta.url));
  return file.buffer.slice(file.byteOffset, file.byteOffset + file.byteLength);
}

/** Reads a field of a JSON object. */
function field(json: unknown, key: string): unknown {
  return typeof json === "object" && json !== null ? Reflect.get(json, key) : undefined;
}

/** The native reference hashes of the corpus, by case name then render format, as parsed JSON. */
const references: unknown = JSON.parse(readFileSync(new URL("references.json", CONFORMANCE), "utf8"));

/** IEEE subnormal arithmetic, every subnormal kept, written as a literal. */
export const IEEE_SUBNORMALS = { binary32: { operands: true, results: true }, binary64: { operands: true, results: true } } as const;

/** The `ready` message of a processor whose thread keeps every subnormal. */
export const READY = { type: "ready", subnormals: IEEE_SUBNORMALS } as const;

/** The patch file of the sine-440 case, byte for byte: never parsed and written again. */
export const SINE_PATCH = new Uint8Array(readFileSync(new URL("patches/sine-440.json", CONFORMANCE)));

/**
 * The least peak of {@link SINE_PATCH}'s 440 Hz sine at 48 kHz, rendered raw in binary32 over
 * whole periods and up to ten seconds: each crest lies within half a frame's step of a frame,
 * `x = π · 440 / 48,000` radians, where the sine is at least `cos x ≥ 1 - x²/2`; less the
 * oscillator's error in binary32, below 2^-21 (`engine.test.ts`, "derives the full-scale peak
 * of the sine case with room for the oscillator").
 */
export const FULL_SCALE_PEAK = 1 - ((Math.PI * 440) / 48_000) ** 2 / 2 - 2 ** -21;

/** A case of the conformance corpus, read from its files. */
export interface CorpusCase {
  /** Name of the case: its file name without `.json`, shared by its patch and its reference. */
  readonly name: string;
  /** Sample rate of the case, in hertz. */
  readonly rate: number;
  /** Duration of the case, in frames. */
  readonly frames: number;
  /** The bytes of its patch file, unchanged. */
  readonly patch: Uint8Array;
  /** The output stage it renders through, as the engine takes it: raw when the case names none. */
  readonly output: Output;
}

/** The names of the `.json` files of a corpus directory, sorted. */
function jsonNames(directory: string): string[] {
  return readdirSync(new URL(directory, CONFORMANCE))
    .filter((file) => file.endsWith(".json"))
    .map((file) => file.slice(0, -".json".length))
    .sort();
}

/** Every case of the corpus, sorted by name, each read as the oracle reads it. */
export const CORPUS: readonly CorpusCase[] = jsonNames("cases/").map((name) => {
  // Read by the oracle's parser, which accepts and refuses the same case files as audio-cli.
  const { rate, frames, output } = parseCase(readFileSync(new URL(`cases/${name}.json`, CONFORMANCE), "utf8"), name);
  return {
    name,
    rate,
    frames,
    patch: new Uint8Array(readFileSync(new URL(`patches/${name}.json`, CONFORMANCE))),
    // A raw stage has no limiter; a protected case's lookahead is its maximum too, the
    // limiter's other settings the defaults.
    output: output.mode === "raw" ? RAW_OUTPUT : { mode: output.mode, maximumLookahead: output.lookahead, detector: output.detector, limiter: { ...DEFAULT_LIMITER, lookahead: output.lookahead } },
  };
});

/**
 * The keys of the shared test matrix, each read once below but where a hint runs (`hint_…`), read by
 * the tests of the tools that give hints: a key added to the file fails here until it is named.
 */
const MATRIX_KEYS = ["hint_directories", "hint_repository", "hint_staged", "host_buffer_sizes", "locales", "precisions", "sample_rates", "time_zones"] as const;

/** The shared test matrix (conformance/test-matrix.json), parsed JSON. */
const matrix: unknown = JSON.parse(readFileSync(new URL("test-matrix.json", CONFORMANCE), "utf8"));
if (typeof matrix !== "object" || matrix === null || Object.keys(matrix).sort().join() !== MATRIX_KEYS.join()) {
  throw new Error(`the test matrix must have exactly the keys ${MATRIX_KEYS.join(", ")}`);
}

/** One key of the shared test matrix: a list of positive whole numbers. */
function matrixValues(key: "host_buffer_sizes" | "precisions" | "sample_rates"): readonly number[] {
  const values = field(matrix, key);
  if (!Array.isArray(values) || !values.every((value): value is number => Number.isSafeInteger(value) && Number(value) > 0)) {
    throw new Error(`invalid test matrix: ${key} is not a list of positive whole numbers`);
  }
  return values;
}

/** Every sample rate of the shared test matrix, in hertz. */
export const SAMPLE_RATES: readonly number[] = matrixValues("sample_rates");

/** Every host buffer size of the shared test matrix, in frames: how hosts split time. */
export const HOST_BUFFER_SIZES: readonly number[] = matrixValues("host_buffer_sizes");

/**
 * Every precision of the shared test matrix, by name: `precisions` gives their widths in
 * bits, 64 for binary64 and 32 for binary32.
 */
export const PRECISION_NAMES: readonly ("binary64" | "binary32")[] = matrixValues("precisions").map((bits) => {
  if (bits === 64) {
    return "binary64";
  }
  if (bits === 32) {
    return "binary32";
  }
  throw new Error(`invalid test matrix: no precision of ${String(bits)} bits`);
});

/** One key of the shared test matrix: a non-empty list of strings. */
function matrixStrings(key: "locales" | "time_zones"): readonly [string, ...string[]] {
  const values = field(matrix, key);
  if (!Array.isArray(values) || !values.every((value): value is string => typeof value === "string")) {
    throw new Error(`invalid test matrix: ${key} is not a list of strings`);
  }
  const [first, ...rest] = values;
  if (first === undefined) {
    throw new Error(`invalid test matrix: ${key} is empty`);
  }
  return [first, ...rest];
}

/** Every IANA time zone of the shared test matrix: the browsers of the end-to-end tests run in them. */
export const TIME_ZONES = matrixStrings("time_zones");

/** Every locale of the shared test matrix (BCP 47 tags): the browsers of the end-to-end tests run in them. */
export const LOCALES = matrixStrings("locales");

/** The names of the patch files of the corpus, sorted. */
export const PATCH_NAMES: readonly string[] = jsonNames("patches/");

/**
 * The native reference hashes of the corpus, by case name, each with exactly one hash per
 * render format.
 */
export const REFERENCES: ReadonlyMap<string, Readonly<Record<RenderFormat, string>>> = new Map(
  Object.entries(typeof references === "object" && references !== null ? references : {}).map(([name, hashes]: [string, unknown]) => {
    if (typeof hashes !== "object" || hashes === null || Object.keys(hashes).sort().join() !== [...RENDER_FORMATS].sort().join()) {
      throw new Error(`references.json: ${name} has not exactly one hash per render format`);
    }
    const hash = (format: RenderFormat): string => String(Reflect.get(hashes, format));
    return [name, { binary64: hash("binary64"), "binary64-as-binary32": hash("binary64-as-binary32"), binary32: hash("binary32") }];
  }),
);

/** The reference hash of the case `name` in `format`; throws when it has none. */
export function reference(name: string, format: RenderFormat): string {
  const hashes = REFERENCES.get(name);
  if (hashes === undefined) {
    throw new Error(`no reference for ${name}`);
  }
  return hashes[format];
}

/** Throws, naming `what`, unless `json` is an object whose keys are exactly `keys`, in any order. */
function exactKeys(json: unknown, keys: readonly string[], what: string): void {
  if (typeof json !== "object" || json === null || Array.isArray(json) || Object.keys(json).sort().join() !== [...keys].sort().join()) {
    throw new Error(`live.json: ${what} has not exactly the keys ${keys.join(", ")}`);
  }
}

/** The number at `key` of `json`; throws, naming `key`, unless it is one. */
function numberField(json: unknown, key: string): number {
  const value = field(json, key);
  if (typeof value !== "number") {
    throw new Error(`live.json: ${key} is not a number`);
  }
  return value;
}

/** The limiter's settings of `json`, read exactly: its ceiling, lookahead, release and adaptivity. */
function liveSettings(json: unknown): LimiterSettings {
  exactKeys(json, ["adaptivity", "ceiling", "lookahead", "release"], "a limiter's settings");
  return { ceiling: numberField(json, "ceiling"), lookahead: numberField(json, "lookahead"), release: numberField(json, "release"), adaptivity: numberField(json, "adaptivity") };
}

/** A change of the live vector, made before the block `block` of the default engine block: the limiter's settings set, or a parameter's change stamped. */
export type LiveChange =
  | {
      /** The limiter's settings. */
      readonly kind: "limiter";
      /** The block, from 0, before which the settings are set. */
      readonly block: number;
      /** The limiter's settings set. */
      readonly limiter: LimiterSettings;
    }
  | {
      /** A parameter's change. */
      readonly kind: "param";
      /** The block, from 0, before which the change is stamped. */
      readonly block: number;
      /** The box, by its id in the patch. */
      readonly box: number;
      /** The parameter, by its name. */
      readonly name: string;
      /** Its frame inside its block. */
      readonly frame: number;
      /** The value stamped. */
      readonly value: number;
      /** Its ramp, in microseconds, or `undefined` for its parameter's own. */
      readonly ramp: number | undefined;
    };

/** The keys of the live vector whose values are whole numbers, written as such: digits only. */
const LIVE_WHOLE_KEYS: ReadonlySet<string> = new Set(["block", "box", "frame", "frames", "ramp", "sample_rate"]);

/**
 * The live vector of `text`, parsed: a number at a key of {@link LIVE_WHOLE_KEYS} not
 * written as digits alone (`-1`, `17.0`, `2e3`), which serde refuses as an integer and
 * `JSON.parse` cannot tell from one, read as `NaN`, so that it is refused as no whole number.
 * @throws {SyntaxError} when `text` is not JSON.
 */
export function parseLive(text: string): unknown {
  return JSON.parse(text, (key: string, value: unknown, context?: unknown): unknown => {
    const source = typeof context === "object" && context !== null && "source" in context ? context.source : undefined;
    return typeof value === "number" && LIVE_WHOLE_KEYS.has(key) && (typeof source !== "string" || !/^(?:0|[1-9][0-9]*)$/u.test(source)) ? Number.NaN : value;
  });
}

/** The whole number at `key` of `json`, from 0 to `max`; `undefined` when it is anything else. */
function liveWhole(json: unknown, key: string, max: number): number | undefined {
  const value = field(json, key);
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0 && value <= max ? value : undefined;
}

/** Whether `json` is an object whose keys are exactly `keys`, in any order. */
function hasExactKeys(json: unknown, keys: readonly string[]): boolean {
  return typeof json === "object" && json !== null && !Array.isArray(json) && Object.keys(json).sort().join() === [...keys].sort().join();
}

/**
 * The change `index` of the live vector read exactly, or why not, as `audio-host`'s test
 * reader says it: its keys `block` and one of `limiter` and `param`, a parameter's change
 * with its ramp or without it, its integers whole numbers to 2^53 - 1 (a box within 32
 * bits), its value finite.
 */
function liveChange(json: unknown, index: number): LiveChange | string {
  const block = liveWhole(json, "block", Number.MAX_SAFE_INTEGER);
  if (block === undefined) {
    return `change ${String(index)}: its block is not a whole number from 0 to ${String(Number.MAX_SAFE_INTEGER)}`;
  }
  const at = (why: string): string => `change ${String(index)} at block ${String(block)}: ${why}`;
  if (hasExactKeys(json, ["block", "limiter"])) {
    return { kind: "limiter", block, limiter: liveSettings(field(json, "limiter")) };
  }
  if (!hasExactKeys(json, ["block", "param"])) {
    return at("a change sets either the limiter or a parameter, exactly one");
  }
  const param = field(json, "param");
  if (!hasExactKeys(param, ["box", "frame", "name", "ramp", "value"]) && !hasExactKeys(param, ["box", "frame", "name", "value"])) {
    return at("a parameter's change has not exactly the keys box, name, frame, value and optionally ramp");
  }
  const box = liveWhole(param, "box", 0xff_ff_ff_ff);
  if (box === undefined) {
    return at("its box is not a whole number from 0 to 4294967295");
  }
  const frame = liveWhole(param, "frame", Number.MAX_SAFE_INTEGER);
  if (frame === undefined) {
    return at(`its frame is not a whole number from 0 to ${String(Number.MAX_SAFE_INTEGER)}`);
  }
  const withRamp = hasExactKeys(param, ["box", "frame", "name", "ramp", "value"]);
  const ramp = withRamp ? liveWhole(param, "ramp", Number.MAX_SAFE_INTEGER) : undefined;
  if (withRamp && ramp === undefined) {
    return at(`its ramp is not a whole number from 0 to ${String(Number.MAX_SAFE_INTEGER)}`);
  }
  const value = field(param, "value");
  if (typeof value !== "number" || !Number.isFinite(value)) {
    return at("its value is not a finite number");
  }
  const name = field(param, "name");
  if (typeof name !== "string") {
    return at("its name is not a string");
  }
  return { kind: "param", block, box, name, frame, value, ramp };
}

/** The changes of the live vector `json`, each read ({@link liveChange}), or the first refusal. */
function liveChanges(json: unknown): readonly LiveChange[] | string {
  const changes = field(json, "changes");
  if (!Array.isArray(changes)) {
    throw new Error("live.json: changes is not a list");
  }
  const read: LiveChange[] = [];
  for (const [index, change] of changes.entries()) {
    const each = liveChange(change, index);
    if (typeof each === "string") {
      return each;
    }
    read.push(each);
  }
  return read;
}

/** The block of `change` and, for a parameter's change, its frame inside it. */
function liveStamp(change: LiveChange): LiveStamp {
  return { block: change.block, frame: change.kind === "param" ? change.frame : undefined };
}

/** A change's place in the live vector: its block, and the frame inside it of a parameter's change, `undefined` for the limiter's. */
export interface LiveStamp {
  /** Its block. */
  readonly block: number;
  /** Its frame inside its block, a parameter's change only. */
  readonly frame: number | undefined;
}

/** The live vector of the limiter's settings and a box's parameters (`conformance/live.json`), which `audio-host`'s tests and `audio-cli` render natively. */
export interface LiveVector {
  /** The bytes of its patch, one of the corpus, unchanged. */
  readonly patch: Uint8Array;
  /** Its sample rate, in hertz. */
  readonly rate: number;
  /** The frames rendered, whole blocks of the default engine block. */
  readonly frames: number;
  /** Its output stage, protected. */
  readonly output: ProtectedOutput;
  /** The changes, in order, each before its block. */
  readonly changes: readonly LiveChange[];
  /** The hash of its render in each render format, from `live-references.json`, which `bless` writes. */
  readonly hashes: Readonly<Record<RenderFormat, string>>;
}

/**
 * Why a live vector of `frames` frames, its changes at `stamps`, is refused, as `audio-cli`
 * and `audio-host`'s tests refuse it (the shared corpus `conformance/invalid/live/`): frames
 * above 2^29 (the longest case), a change at or past the end, or after one at a later block,
 * or a parameter's change at a frame past its block; `undefined` when it is taken.
 */
export function liveRefusal(frames: number, stamps: readonly LiveStamp[]): string | undefined {
  if (frames > 536_870_912) {
    return `frames must be at most 536870912, got ${String(frames)}`;
  }
  const count = Math.floor(frames / DEFAULT_ENGINE_BLOCK);
  let earlier = 0;
  for (const { block, frame } of stamps) {
    if (block >= count) {
      return `a change at block ${String(block)}, past the end of its ${String(count)} blocks`;
    }
    if (block < earlier) {
      return `a change at block ${String(block)} after one at block ${String(earlier)}, out of order`;
    }
    if (frame !== undefined && frame >= DEFAULT_ENGINE_BLOCK) {
      return `a parameter's change at frame ${String(frame)} of block ${String(block)}, past its ${String(DEFAULT_ENGINE_BLOCK)} frames`;
    }
    earlier = block;
  }
  return undefined;
}

/** A live vector of the shared rejection corpus, read as far as this reader reads it without an engine. */
export interface InvalidLive {
  /** Its name, without `.json`. */
  readonly name: string;
  /** Why it is refused before any engine reads it, or what an engine must refuse: its patch's bytes, its rate and its changes. */
  readonly read: string | { readonly patch: Uint8Array; readonly rate: number; readonly changes: readonly LiveChange[] };
}

/**
 * Why this reader refuses the live vector `text` before any engine reads it: it does not
 * parse, a change is not one it reads, or a change's place is refused ({@link liveRefusal});
 * else its patch's bytes, its rate and its changes, for an engine to resolve its
 * parameters.
 */
export function readInvalidLive(text: string): InvalidLive["read"] {
  let json: unknown;
  try {
    json = parseLive(text);
  } catch (error: unknown) {
    return error instanceof SyntaxError ? error.message : String(error);
  }
  const changes = liveChanges(json);
  if (typeof changes === "string") {
    return changes;
  }
  const frames = liveWhole(json, "frames", Number.MAX_SAFE_INTEGER);
  if (frames === undefined) {
    throw new Error("invalid live vector: frames is not a whole number");
  }
  const refusal = liveRefusal(frames, changes.map(liveStamp));
  return refusal ?? { patch: new Uint8Array(readFileSync(new URL(`patches/${String(field(json, "patch"))}.json`, CONFORMANCE))), rate: numberField(json, "sample_rate"), changes };
}

/** Each live vector of the shared rejection corpus (`conformance/invalid/live/`), by its name without `.json`, sorted, read ({@link readInvalidLive}). */
export const INVALID_LIVE: readonly InvalidLive[] = readdirSync(new URL("invalid/live/", CONFORMANCE))
  .sort()
  .map((file: string) => ({ name: file.replace(/\.json$/u, ""), read: readInvalidLive(readFileSync(new URL(`invalid/live/${file}`, CONFORMANCE), "utf8")) }));

/** The text of the live vector, `conformance/live.json`. */
export const LIVE_TEXT = readFileSync(new URL("live.json", CONFORMANCE), "utf8");

/** The live vector, read whole, its keys exactly those `audio-host`'s tests read too, and refused as every reader refuses it ({@link liveRefusal}). */
export const LIVE_VECTOR: LiveVector = ((): LiveVector => {
  const json = parseLive(LIVE_TEXT);
  exactKeys(json, ["changes", "frames", "output", "patch", "sample_rate"], "the vector");
  const output = field(json, "output");
  exactKeys(output, ["detector", "limiter", "maximum_lookahead", "mode"], "its output stage");
  const detector = DETECTORS.find((name: Detector) => name === field(output, "detector"));
  if (field(output, "mode") !== "protected" || detector === undefined) {
    throw new Error("live.json: not a protected output stage of a detector of the engine");
  }
  const read = liveChanges(json);
  if (typeof read === "string") {
    throw new Error(`live.json: ${read}`);
  }
  const refusal = liveRefusal(numberField(json, "frames"), read.map(liveStamp));
  if (refusal !== undefined) {
    throw new Error(`live.json: ${refusal}`);
  }
  // Its hashes, which `audio-cli bless` (`cargo xtask bless`) writes beside it.
  const hashes: unknown = JSON.parse(readFileSync(new URL("live-references.json", CONFORMANCE), "utf8"));
  exactKeys(hashes, RENDER_FORMATS, "its hashes");
  const hash = (format: RenderFormat): string => String(field(hashes, format));
  return {
    patch: new Uint8Array(readFileSync(new URL(`patches/${String(field(json, "patch"))}.json`, CONFORMANCE))),
    rate: numberField(json, "sample_rate"),
    frames: numberField(json, "frames"),
    output: { mode: "protected", maximumLookahead: numberField(output, "maximum_lookahead"), detector, limiter: liveSettings(field(output, "limiter")) },
    changes: read,
    hashes: { binary64: hash("binary64"), "binary64-as-binary32": hash("binary64-as-binary32"), binary32: hash("binary32") },
  };
})();

/** A patch the engine rejects: an unknown box. */
export const UNKNOWN_BOX = new TextEncoder().encode('{"format":1,"nodes":[{"id":1,"box":"nope~"}],"connections":[]}');

/** A valid patch with no output. */
export const SILENT_PATCH = new TextEncoder().encode('{"format":1,"nodes":[{"id":1,"box":"osc~"}],"connections":[]}');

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
    bytes.push(rest > 0 ? low + 128 : low);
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
  readonly name: string;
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
const PARAMS: Readonly<Record<string, readonly ValueType[]>> = {
  engine_input: ["i32"],
  engine_load: ["i32", "i32"],
  engine_output: ["i32", "f64", "i32", "f64", "f64", "f64", "f64"],
  engine_limiter: ["f64", "f64", "f64", "f64"],
  engine_protect: ["i32"],
  engine_param: ["i32"],
  engine_change: ["i32", "i64", "f64", "i32", "i64"],
};

/** What each engine export returns when no `body` is given: 1, except these. */
const ANSWERS: Readonly<Record<string, number>> = {
  engine_abi_version: 0x5059_0006,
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
  const typeSection = options.imports === true ? [...types, [0x60, 0x00, 0x00]] : types;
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

/** Builds a patch: one oscillator per frequency, each into its own inlet of one output. */
export function oscillators(frequencies: readonly number[]): Uint8Array {
  const nodes = [{ id: 0, box: "dac~" }, ...frequencies.map((frequency, index) => ({ id: index + 1, box: "osc~", params: { frequency } }))];
  const connections = frequencies.map((_frequency, index) => ({ from: [index + 1, 0], to: [0, index] }));
  return new TextEncoder().encode(JSON.stringify({ format: 1, nodes, connections }));
}

/** Throws `value` as it is, an error or not, as a callee may: through a generator, which can throw anything. */
export function rethrow(value: unknown): never {
  const generator = (function* paused(): Generator<undefined, never> {
    yield undefined;
    throw new Error("resumed");
  })();
  generator.next();
  generator.throw(value);
  throw new Error("not thrown");
}
