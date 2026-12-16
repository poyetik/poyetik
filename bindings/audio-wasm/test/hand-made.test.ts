import { expect, test } from "vitest";
import { ALTERNATE_SLOT, COUNT_SLOT, engineFunctions, FREE_ADDRESS, FREE_END, handMadeBytes, handMadeModule, INPUT_ADDRESS, REPORT_ADDRESS, sameBody, type HandMadeBody } from "./fixtures.ts";

/**
 * The interface's identity and version a hand-made module answers by default, written as the
 * fact it is ("PY" and version 6), never read from the code that answers it.
 */
const INTERFACE = 0x5059_0006;

/** Calls the export `name` of `instance` with no argument, as JavaScript receives its answer. */
function answer(instance: WebAssembly.Instance, name: string): unknown {
  const exported = instance.exports[name];
  return typeof exported === "function" ? Reflect.apply(exported, undefined, []) : undefined;
}

test("encodes every answer an i32 holds, each sign at the edges of LEB128's bytes", () => {
  // The edges of signed LEB128: 63 and -64 in one byte, 64 and -65 in two, 8191 and -8192 in
  // two, 8192 and -8193 in three, 2^20 - 1 and -2^20 in three, 2^20 and -2^20 - 1 in four,
  // 2^27 - 1 and -2^27 in four, 2^27 and -2^27 - 1 in five; and the ends of the type.
  const answers = [
    0, 1, -1, 63, -64, 64, -65, 8191, -8192, 8192, -8193, 2 ** 20 - 1, -(2 ** 20), 2 ** 20, -(2 ** 20) - 1, 2 ** 27 - 1, -(2 ** 27), 2 ** 27, -(2 ** 27) - 1, 2 ** 31 - 1,
    -(2 ** 31),
  ];
  for (const value of answers) {
    const functions = engineFunctions({ engine_channels: { i32: value } });
    const instance = new WebAssembly.Instance(handMadeModule({ memory: true, functions }), {});
    expect(answer(instance, "engine_channels"), String(value)).toBe(value);
  }
  // The unsigned half, written as positive numbers, comes back as the same bits; -0 is 0.
  for (const value of [2 ** 31, 2 ** 32 - 1]) {
    const functions = engineFunctions({ engine_channels: { i32: value } });
    const instance = new WebAssembly.Instance(handMadeModule({ memory: true, functions }), {});
    expect(Number(answer(instance, "engine_channels")) >>> 0, String(value)).toBe(value);
  }
  const zero = new WebAssembly.Instance(handMadeModule({ memory: true, functions: engineFunctions({ engine_channels: { i32: -0 } }) }), {});
  expect(answer(zero, "engine_channels")).toBe(0);
});

test("refuses an answer that is not an integer in [-2^31, 2^32), in every body that takes one", () => {
  for (const value of [2 ** 32, -(2 ** 31) - 1, 0.5, Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
    const answering = engineFunctions({ engine_channels: { i32: value } });
    expect(() => handMadeBytes({ memory: true, functions: answering }), String(value)).toThrow(new RangeError(`engine_channels answers ${String(value)}, not an integer in [-2^31, 2^32)`));
    for (const index of [0, 1, 2, 3] as const) {
      const words: [number, number, number, number] = [0, 0, 0, 0];
      words[index] = value;
      const reporting = engineFunctions({ engine_replaced: { report: words } });
      expect(() => handMadeBytes({ memory: true, functions: reporting }), `${String(value)} at ${String(index)}`).toThrow(new RangeError(`engine_replaced's report word ${String(index)} is ${String(value)}, not an integer in [-2^31, 2^32)`));
    }
    // A counting report's words follow its count: words 1 to 3.
    for (const index of [0, 1, 2] as const) {
      const words: [number, number, number] = [0, 0, 0];
      words[index] = value;
      const counting = engineFunctions({ engine_replaced: { countingReport: words } });
      expect(() => handMadeBytes({ memory: true, functions: counting }), `${String(value)} at ${String(index)}, counting`).toThrow(new RangeError(`engine_replaced's report word ${String(index + 1)} is ${String(value)}, not an integer in [-2^31, 2^32)`));
    }
  }
});

test("imports one function from env, f, and exports each of its own after it", () => {
  const imports = handMadeModule({ memory: true, imports: true, functions: engineFunctions() });
  expect(WebAssembly.Module.imports(imports)).toStrictEqual([{ module: "env", name: "f", kind: "function" }]);
  const instance = new WebAssembly.Instance(imports, { env: { f: () => undefined } });
  expect([answer(instance, "engine_abi_version"), answer(instance, "engine_lookahead_pending")]).toStrictEqual([INTERFACE, 0]);
});

test("imports nothing unless asked (imports: false does not compile, test/types/hand-made-forms.ts)", () => {
  const module = handMadeModule({ memory: true, functions: engineFunctions() });
  expect(WebAssembly.Module.imports(module)).toStrictEqual([]);
  const instance = new WebAssembly.Instance(module, {});
  expect([answer(instance, "engine_abi_version"), answer(instance, "engine_lookahead_pending")]).toStrictEqual([INTERFACE, 0]);
});

test("gives each function the body named for it, and every other its default answer", () => {
  const instance = new WebAssembly.Instance(handMadeModule({ memory: true, functions: engineFunctions({ engine_channels: { i32: 5 }, engine_process: "counting" }) }), {});
  expect([answer(instance, "engine_channels"), answer(instance, "engine_process"), answer(instance, "engine_process"), answer(instance, "engine_lookahead_pending"), answer(instance, "engine_load")]).toStrictEqual([5, 1, 2, 0, 1]);
});

test("gives every function the same body with sameBody", () => {
  const instance = new WebAssembly.Instance(handMadeModule({ memory: true, functions: sameBody({ i32: 9 }) }), {});
  expect([answer(instance, "engine_abi_version"), answer(instance, "engine_lookahead_pending"), answer(instance, "engine_channels")]).toStrictEqual([9, 9, 9]);
});

test("refuses a function exported twice, naming it", () => {
  expect(() => handMadeBytes({ memory: true, functions: [...engineFunctions(), ...engineFunctions().slice(0, 1)] })).toThrow(new RangeError("hand-made module: engine_abi_version exported twice"));
});

test("shares one count between every counting body of a module, and keeps the counting report's own", () => {
  const instance = new WebAssembly.Instance(handMadeModule({ memory: true, functions: engineFunctions({ engine_process: "counting", engine_channels: "counting", engine_replaced: { countingReport: [5, 1, 2] } }) }), {});
  expect([answer(instance, "engine_process"), answer(instance, "engine_channels"), answer(instance, "engine_process")]).toStrictEqual([1, 2, 3]);
  const memory = instance.exports["memory"];
  const words = (): number[] => (memory instanceof WebAssembly.Memory ? [...new Uint32Array(memory.buffer, REPORT_ADDRESS, 4)] : []);
  answer(instance, "engine_replaced");
  answer(instance, "engine_replaced");
  expect(words()).toStrictEqual([2, 5, 1, 2]);
});

/** The bytes of a module of one function, `engine_process(i32)`, with `body`. */
function oneFunction(body: HandMadeBody): Uint8Array {
  return handMadeBytes({ memory: true, functions: [{ name: "engine_process", params: ["i32"], body }] });
}

test("encodes the bodies that keep words in the bytes they had before their addresses were named", () => {
  // The code section's bodies (their count, then each body's size, locals and code), captured
  // from the encoder before its addresses were named: the kept words at 1032 and 1024, the
  // sample at 2048 and the block addresses 2048 and 4096, the report from 1040.
  const code = (bytes: Uint8Array): number[] => [...bytes.slice(59)];
  expect(code(oneFunction("counting"))).toStrictEqual([0x01, 0x17, 0x00, 0x41, 0x88, 0x08, 0x41, 0x88, 0x08, 0x28, 0x02, 0x00, 0x41, 0x01, 0x6a, 0x36, 0x02, 0x00, 0x41, 0x88, 0x08, 0x28, 0x02, 0x00, 0x0b]);
  expect(code(oneFunction("alternate"))).toStrictEqual([
    0x01, 0x27, 0x00, 0x41, 0x80, 0x10, 0x43, 0x00, 0x00, 0x80, 0x3e, 0x38, 0x02, 0x00, 0x41, 0x80, 0x08, 0x41, 0x80, 0x10, 0x41, 0x80, 0x08, 0x28, 0x02, 0x00, 0x6b, 0x36, 0x02, 0x00, 0x41, 0x80, 0x08, 0x28, 0x02, 0x00,
    0x41, 0x80, 0x10, 0x6a, 0x0b,
  ]);
  expect(code(oneFunction({ countingReport: [5, 1, 2] }))).toStrictEqual([
    0x01, 0x2c, 0x00, 0x41, 0x90, 0x08, 0x41, 0x90, 0x08, 0x28, 0x02, 0x00, 0x41, 0x01, 0x6a, 0x36, 0x02, 0x00, 0x41, 0x94, 0x08, 0x41, 0x05, 0x36, 0x02, 0x00, 0x41, 0x98, 0x08, 0x41, 0x01, 0x36, 0x02, 0x00, 0x41, 0x9c,
    0x08, 0x41, 0x02, 0x36, 0x02, 0x00, 0x41, 0x90, 0x08, 0x0b,
  ]);
});

test("names the first address no body keeps, 1056, past the report's four words", () => {
  expect(FREE_ADDRESS).toBe(1056);
  expect(REPORT_ADDRESS).toBe(1040);
});

test("ends the free room at 2048, where an alternate body writes its sample, the only write past the free address", () => {
  expect(FREE_END).toBe(2048);
  const bodies: readonly HandMadeBody[] = ["counting", "alternate", "nan", { countingReport: [5, 1, 2] }, { report: [7, 5, 1, 2] }];
  const past = bodies.map((body) => {
    const instance = new WebAssembly.Instance(handMadeModule({ memory: true, functions: [{ name: "engine_process", params: ["i32"], body }] }), {});
    for (let call = 0; call !== 3; call += 1) {
      answer(instance, "engine_process");
    }
    return written(instance, FREE_ADDRESS);
  });
  // 0.25 in binary32, 0x3e800000, little-endian: its two high bytes only, 0x80 then 0x3e.
  expect(past).toStrictEqual([[], [2050, 2051], [], [], []]);
});

test("answers as its largest patch the room between the input and the lowest kept word", () => {
  const instance = new WebAssembly.Instance(handMadeModule({ memory: true, functions: engineFunctions() }), {});
  expect(answer(instance, "engine_input")).toBe(INPUT_ADDRESS);
  expect(answer(instance, "engine_max_patch_bytes")).toBe(Math.min(ALTERNATE_SLOT, COUNT_SLOT, REPORT_ADDRESS) - INPUT_ADDRESS);
});

/** The addresses at or past `from` in the whole memory of `instance` whose byte is not zero. */
function written(instance: WebAssembly.Instance, from: number): number[] {
  const memory = instance.exports["memory"];
  const bytes = memory instanceof WebAssembly.Memory ? new Uint8Array(memory.buffer) : new Uint8Array(1).fill(1);
  return [...bytes.keys()].filter((address) => address >= from && bytes[address] !== 0);
}

test("keeps no word at or past the free address, in any body that keeps or writes one", () => {
  const bodies: readonly HandMadeBody[] = ["counting", "alternate", "nan", { countingReport: [5, 1, 2] }, { report: [7, 5, 1, 2] }];
  for (const body of bodies) {
    const instance = new WebAssembly.Instance(handMadeModule({ memory: true, functions: [{ name: "engine_process", params: ["i32"], body }] }), {});
    for (let call = 0; call !== 3; call += 1) {
      answer(instance, "engine_process");
    }
    expect(written(instance, FREE_ADDRESS).filter((address) => address < FREE_END), JSON.stringify(body)).toStrictEqual([]);
  }
  // The control: the same scan from the report's address sees the words a report body wrote.
  const reporting = new WebAssembly.Instance(handMadeModule({ memory: true, functions: [{ name: "engine_process", params: ["i32"], body: { report: [7, 5, 1, 2] } }] }), {});
  answer(reporting, "engine_process");
  expect(written(reporting, REPORT_ADDRESS)).toStrictEqual([1040, 1044, 1048, 1052]);
});
