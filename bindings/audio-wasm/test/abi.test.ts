// The engine interface's one table (`abi.ts`'s `FUNCTIONS` and `PARAMS`) against both of
// its readers: `readExports` reads exactly its names, and each signature it gives is the
// built engine's own, linked by the WebAssembly JS API, which refuses an import whose type
// differs from the function given to it (a control shows it refuses a mismatch); and the
// shared rules of the C interface.
import { describe, expect, test } from "vitest";
import { leb, name, section } from "@poyetik/wasm-build/testing/assemble";
import { FUNCTIONS, MAX_STAMP, NO_HANDLE, PARAMS, RAMP_GIVEN, RAMP_OWN, boxId, nameFits, patchTooLarge, readExports, sampleRate, stamp, type ValueType } from "../ts/abi.ts";
import { engineFunctions, handMadeModule, wasmBytes } from "./fixtures.ts";

/** The code of each value type in a module's type section (the WebAssembly specification). */
const CODES: Readonly<Record<ValueType, number>> = { i32: 0x7f, i64: 0x7e, f64: 0x7c };

/** A module importing one function `env.f` of `params` returning an `i32`, encoded with wasm-build's encoder, apart from the hand-made one. */
function importing(params: readonly ValueType[]): WebAssembly.Module {
  const type = [0x60, ...leb(params.length), ...params.map((each) => CODES[each]), 0x01, 0x7f];
  return new WebAssembly.Module(
    new Uint8Array([...[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00], ...section(0x01, [0x01, ...type]), ...section(0x02, [0x01, ...name("env"), ...name("f"), 0x00, 0x00])]),
  );
}

/** Instantiates `importing(params)` with `given` as its import: the error the link raises, or null when it links. */
function link(params: readonly ValueType[], given: WebAssembly.ImportValue): unknown {
  try {
    new WebAssembly.Instance(importing(params), { env: { f: given } });
    return null;
  } catch (error: unknown) {
    return error;
  }
}

/**
 * What the pinned Node.js's V8 (`.node-version`) throws when a module's import `env.f` is given
 * a function of another type: the same at every run, so asserted whole.
 */
const MISMATCH = new WebAssembly.LinkError('WebAssembly.Instance(): Import #0 module="env" function="f": imported function does not match the expected type');

/** The built engine's exports. */
const engine = new WebAssembly.Instance(new WebAssembly.Module(wasmBytes())).exports;

/** The built engine's export `each`, which must be there. */
function exported(each: string): WebAssembly.ExportValue {
  const value = engine[each];
  if (value === undefined) {
    throw new Error(`the built engine exports no ${each}`);
  }
  return value;
}

test("readExports reads exactly the functions FUNCTIONS names, and the memory", () => {
  const instance = new WebAssembly.Instance(handMadeModule({ memory: true, functions: engineFunctions() }));
  const read = new Set<string>();
  const recording = new Proxy(instance.exports, {
    get(target, key, receiver): unknown {
      if (typeof key === "string") {
        read.add(key);
      }
      return Reflect.get(target, key, receiver);
    },
  });
  readExports(recording);
  expect([...read].sort()).toStrictEqual(["memory", ...FUNCTIONS].sort());
});

test("the built engine exports exactly the functions FUNCTIONS names and its memory, each list against the other", () => {
  const names = WebAssembly.Module.exports(new WebAssembly.Module(wasmBytes())).map((each) => each.name);
  const named: readonly string[] = ["memory", ...FUNCTIONS];
  const unmatched = (exports: readonly string[], listed: readonly string[]): [string[], string[]] => [exports.filter((each) => !listed.includes(each)), listed.filter((each) => !exports.includes(each))];
  expect(unmatched(names, named)).toStrictEqual([[], []]);
  // The control: an export the list lacks, and a listed name the module lacks, each seen.
  expect([unmatched(names, named.slice(1)), unmatched(names.slice(1), named)]).toStrictEqual([
    [["memory"], []],
    [[], [names[0]]],
  ]);
});

test.each(FUNCTIONS)("%s has the parameters PARAMS gives it, as the built engine exports it", (each) => {
  expect(link(PARAMS[each], exported(each))).toBeNull();
});

test.each(FUNCTIONS)("%s refuses to link with one parameter more, so the link sees a mismatch", (each) => {
  expect(link([...PARAMS[each], "i32"], exported(each))).toStrictEqual(MISMATCH);
});

describe("the shared rules of the C interface", () => {
  test("hold the protocol's constants: the refused handle, the ramp flags, the largest stamp", () => {
    expect([NO_HANDLE, RAMP_OWN, RAMP_GIVEN, MAX_STAMP]).toStrictEqual([2 ** 32 - 1, 0, 1, 2n ** 64n - 1n]);
  });

  test("take a stamp from 0 to 2^64 - 1, and refuse one past either end in its own words", () => {
    expect([stamp("frame", 0n), stamp("ramp", 2n ** 64n - 1n)]).toStrictEqual([0n, 2n ** 64n - 1n]);
    expect(() => stamp("frame", -1n)).toThrow(new RangeError("the frame of a change must be from 0 to 2^64 - 1, not -1"));
    expect(() => stamp("ramp", 2n ** 64n)).toThrow(new RangeError("the ramp of a change must be from 0 to 2^64 - 1, not 18446744073709551616"));
  });

  test("take a sample rate only as a whole number of hertz that fits 32 bits, which the C interface carries", () => {
    expect([sampleRate(0), sampleRate(48_000), sampleRate(2 ** 32 - 1)]).toStrictEqual([0, 48_000, 2 ** 32 - 1]);
    for (const rate of [48_000.5, -1, 2 ** 32, 2 ** 32 + 8000, Number.NaN, Number.POSITIVE_INFINITY]) {
      expect(() => sampleRate(rate)).toThrow(new RangeError(`the sample rate must be a whole number of hertz, not ${String(rate)}`));
    }
  });

  test("take a box id that fits 32 bits, and refuse one past either end or not whole", () => {
    expect([boxId(0), boxId(2 ** 32 - 1)]).toStrictEqual([0, 2 ** 32 - 1]);
    for (const box of [2 ** 32, -1, 1.5, Number.NaN, Number.POSITIVE_INFINITY]) {
      expect(() => boxId(box)).toThrow(new RangeError(`a box id must be a whole number that fits 32 bits, not ${String(box)}`));
    }
  });

  test("take a parameter name up to the longest patch, and refuse one byte more", () => {
    expect(() => {
      nameFits(4, 4);
    }).not.toThrow();
    expect(() => {
      nameFits(5, 4);
    }).toThrow(new RangeError("a parameter name must be at most 4 bytes, not 5"));
  });

  test("tell a patch longer than the longest the engine reads, and none at that length", () => {
    expect([patchTooLarge(4, 4), patchTooLarge(5, 4)]).toStrictEqual([undefined, "patch too large: 5 bytes (at most 4)"]);
  });
});
