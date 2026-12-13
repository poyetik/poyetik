import { describe, expect, test } from "vitest";
import { CountedInstance, CountError, countedEngine, countedModule } from "../../benchmarks/counter.ts";
import { DRIVEN_FRAME_FLOOR } from "../../benchmarks/suite.ts";
import { instrument } from "@poyetik/wasm-build/instrument";
import { ModuleError, RENDER_FORMATS, WasmEngine } from "../../ts/engine.ts";
import { interleave, interleave64, renderHash, STRICT } from "../../ts/hash.ts";
import { CORPUS, SINE_PATCH, UNKNOWN_BOX, engineFunctions, handMadeBytes, reference, wasmBytes } from "../fixtures.ts";
import { assemble, I32_GLOBAL } from "@poyetik/wasm-build/testing/assemble";

/** The built engine module, instrumented and compiled at the first use (a mutant that breaks it fails a test, not the file). */
let compiled: WebAssembly.Module | undefined;

/** {@link compiled}, compiled if needed. */
function counted(): WebAssembly.Module {
  compiled ??= countedModule(new Uint8Array(wasmBytes()));
  return compiled;
}

/** The patch of no box. */
const EMPTY = new TextEncoder().encode('{"format":1,"nodes":[],"connections":[]}');

describe("the instrumented engine module", () => {
  test.each(CORPUS.map((testCase) => [testCase.name, testCase] as const))("renders %s bit-identical to the native engine, as the module does, in every render format", async (name, testCase) => {
    const module = new WebAssembly.Module(instrument(new Uint8Array(wasmBytes())));
    const { patch, rate, frames, output } = testCase;
    const wide = WasmEngine.create(module, patch, rate, "binary64", output);
    const wideChannels = Array.from({ length: wide.channels }, () => new Float64Array(frames));
    wide.render(wideChannels);
    expect(await renderHash(rate, wide.channels, interleave64(wideChannels), "binary64", STRICT)).toBe(reference(name, "binary64"));
    for (const format of RENDER_FORMATS.filter((candidate) => candidate !== "binary64")) {
      const engine = WasmEngine.create(module, patch, rate, format, output);
      const channels = Array.from({ length: engine.channels }, () => new Float32Array(frames));
      engine.render(channels);
      expect(await renderHash(rate, engine.channels, interleave(channels), format, STRICT)).toBe(reference(name, format));
    }
  });
});

test("measures the engine as the bytes it was given, instrumented", () => {
  const bytes = new Uint8Array(wasmBytes());
  const engine = countedEngine(bytes);
  expect(engine.bytes).toBe(bytes.length);
  expect(() => new CountedInstance(engine.module)).not.toThrow();
});

describe("CountedInstance", () => {
  test("counts the same instructions for the same work, in every instance", () => {
    const counts = [0, 1].map(() => {
      const instance = new CountedInstance(counted());
      return [instance.load(SINE_PATCH, 48_000, "binary64-as-binary32"), instance.process(3)];
    });
    expect(counts[0]).toStrictEqual(counts[1]);
    expect(counts[0]?.filter((count) => count <= 0n)).toStrictEqual([]);
  });

  test("counts nothing for no block, and each block of a patch of no box alike", () => {
    const once = new CountedInstance(counted());
    once.load(EMPTY, 48_000, "binary64-as-binary32");
    expect(once.process(0)).toBe(0n);
    const block = once.process(1);
    expect(block).toBeGreaterThan(0n);
    const thrice = new CountedInstance(counted());
    thrice.load(EMPTY, 48_000, "binary64-as-binary32");
    expect(thrice.process(3)).toBe(3n * block);
  });

  test("loads in the render format asked, which changes what a block costs", () => {
    const cost = (format: "binary64" | "binary64-as-binary32" | "binary32"): bigint => {
      const instance = new CountedInstance(counted());
      instance.load(SINE_PATCH, 48_000, format);
      return instance.process(2);
    };
    const [wide, given, narrow] = [cost("binary64"), cost("binary64-as-binary32"), cost("binary32")];
    expect(given).toBeGreaterThan(wide);
    expect(narrow).not.toBe(given);
  });

  test("counts a load that grows with the patch", () => {
    const small = new CountedInstance(counted()).load(EMPTY, 48_000, "binary64-as-binary32");
    expect(new CountedInstance(counted()).load(SINE_PATCH, 48_000, "binary64-as-binary32")).toBeGreaterThan(small);
  });

  test("stamps a change uncounted at the frame it is given, which drives the box in each block it reaches, its engine block the module's", () => {
    const fresh = (): CountedInstance => {
      const instance = new CountedInstance(counted());
      instance.load(SINE_PATCH, 48_000, "binary64-as-binary32");
      return instance;
    };
    const perBlock = (instance: CountedInstance, blocks: number): bigint[] => Array.from({ length: blocks }, () => instance.process(1));
    const steady = fresh();
    expect(steady.blockSize).toBe(64);
    const costliest = perBlock(steady, 8).reduce((most, count) => (count > most ? count : most), 0n);
    // A driven frame tunes (a division and a floor at least, spec/benchmarks.md), which the
    // steady body does once a block: dearer by at least DRIVEN_FRAME_FLOOR instructions a
    // frame.
    const ramped = fresh();
    ramped.ramp({ box: 1, name: "frequency", value: 880, microseconds: 1_000_000n });
    expect(perBlock(ramped, 8).filter((count) => count < costliest + DRIVEN_FRAME_FLOOR * 64n)).toStrictEqual([]);
    // A step in the middle of block 5 leaves blocks 0 to 4 steady and drives block 5.
    const stepped = fresh();
    stepped.ramp({ box: 1, name: "frequency", value: 880, microseconds: 0n, frame: 5n * 64n + 32n });
    expect(perBlock(stepped, 6).map((count) => count >= costliest + DRIVEN_FRAME_FLOOR * 64n)).toStrictEqual([false, false, false, false, false, true]);
  });

  test("refuses a parameter with the engine's words, and a change the engine refuses", () => {
    const instance = new CountedInstance(counted());
    instance.load(SINE_PATCH, 48_000, "binary64-as-binary32");
    expect(() => {
      instance.ramp({ box: 1, name: "pitch", value: 880, microseconds: 1000n });
    }).toThrow(new CountError('the engine refused the parameter: box 1 of the loaded patch has no parameter "pitch"'));
    expect(() => {
      instance.ramp({ box: 9, name: "frequency", value: 880, microseconds: 1000n });
    }).toThrow(new CountError('the engine refused the parameter: box 9 of the loaded patch has no parameter "frequency"'));
    for (let change = 0; change < 1024; change += 1) {
      instance.ramp({ box: 1, name: "frequency", value: 880, microseconds: 1000n });
    }
    expect(() => {
      instance.ramp({ box: 1, name: "frequency", value: 660, microseconds: 1000n });
    }).toThrow(new CountError("the engine refused the change of frequency of box 1 to 660: the engine holds 1024 pending changes already: the change is refused"));
  });

  test("refuses a box, a frame, a duration or a name the interface cannot carry, before writing into the module", () => {
    // engine_input and engine_param trap: reaching either is a trap, never the refusal.
    const functions = engineFunctions().map((func) =>
      func.name === "engine_input" || func.name === "engine_param" ? { ...func, body: "trap" as const } : func.name === "engine_max_patch_bytes" ? { ...func, body: { i32: 4 } } : func,
    );
    const instance = new CountedInstance(countedModule(handMadeBytes({ memory: true, functions })));
    const change = { box: 1, name: "f", value: 880, microseconds: 1000n };
    for (const [refused, error] of [
      [{ ...change, box: 1.5 }, new RangeError("a box id must be a whole number that fits 32 bits, not 1.5")],
      [{ ...change, box: 2 ** 32 }, new RangeError("a box id must be a whole number that fits 32 bits, not 4294967296")],
      [{ ...change, box: -1 }, new RangeError("a box id must be a whole number that fits 32 bits, not -1")],
      [{ ...change, microseconds: -1n }, new RangeError("the ramp of a change must be from 0 to 2^64 - 1, not -1")],
      [{ ...change, microseconds: 2n ** 64n }, new RangeError("the ramp of a change must be from 0 to 2^64 - 1, not 18446744073709551616")],
      [{ ...change, frame: -1n }, new RangeError("the frame of a change must be from 0 to 2^64 - 1, not -1")],
      [{ ...change, frame: 2n ** 64n }, new RangeError("the frame of a change must be from 0 to 2^64 - 1, not 18446744073709551616")],
      [{ ...change, name: "freq" + "u" }, new RangeError("a parameter name must be at most 4 bytes, not 5")],
    ] as const) {
      expect(() => {
        instance.ramp(refused);
      }).toThrow(error);
    }
    // At each limit, the change reaches the module (which traps here).
    for (const reached of [{ ...change, box: 2 ** 32 - 1 }, { ...change, name: "freq" }, { ...change, microseconds: 2n ** 64n - 1n, frame: 2n ** 64n - 1n }]) {
      expect(() => {
        instance.ramp(reached);
      }).toThrow(new WebAssembly.RuntimeError("unreachable"));
    }
  });

  test("refuses a patch longer than the module reads before writing it", () => {
    const functions = engineFunctions().map((func) =>
      func.name === "engine_input" ? { ...func, body: "trap" as const } : func.name === "engine_max_patch_bytes" ? { ...func, body: { i32: 4 } } : func,
    );
    const instance = new CountedInstance(countedModule(handMadeBytes({ memory: true, functions })));
    expect(() => instance.load(new Uint8Array(5), 48_000, "binary32")).toThrow(new CountError("the engine refused the patch: patch too large: 5 bytes (at most 4)"));
    expect(() => instance.load(new Uint8Array(4), 48_000, "binary32")).toThrow(new WebAssembly.RuntimeError("unreachable"));
  });

  test("renders a whole number of blocks, and refuses any other count", () => {
    const instance = new CountedInstance(counted());
    instance.load(SINE_PATCH, 48_000, "binary32");
    expect(instance.process(0)).toBe(0n);
    expect(instance.process(1)).toBeGreaterThan(0n);
    for (const blocks of [-1, 1.5, Number.NaN, Number.POSITIVE_INFINITY]) {
      expect(() => instance.process(blocks)).toThrow(new RangeError(`a count of blocks is a whole number from 0, not ${String(blocks)}`));
    }
  });

  test("tells a refused change in the engine's words, as the module places them", () => {
    const functions = engineFunctions().map((func) =>
      func.name === "engine_change" ? { ...func, body: { i32: 0 } } : func.name === "engine_param" ? { ...func, body: { i32: 7 } } : func.name === "engine_message_ptr" ? { ...func, body: { i32: 1 } } : func.name === "engine_message_len" ? { ...func, body: { i32: 9 } } : func,
    );
    const instance = new CountedInstance(countedModule(handMadeBytes({ memory: true, functions })));
    instance.load(SINE_PATCH, 48_000, "binary64-as-binary32");
    // Its explanation: the 9 bytes at address 1, where engine_input (which answers 1) had the
    // parameter's name written last, so the name itself, read where the module placed it.
    expect(() => {
      instance.ramp({ box: 1, name: "frequency", value: 880, microseconds: 1000n });
    }).toThrow(new CountError("the engine refused the change of frequency of box 1 to 880: frequency"));
  });

  test("dies on an answer of engine_change neither 1 nor 0, naming it", () => {
    const functions = engineFunctions().map((func) => (func.name === "engine_change" ? { ...func, body: { i32: 2 } } : func.name === "engine_param" ? { ...func, body: { i32: 7 } } : func));
    const instance = new CountedInstance(countedModule(handMadeBytes({ memory: true, functions })));
    instance.load(SINE_PATCH, 48_000, "binary64-as-binary32");
    expect(() => {
      instance.ramp({ box: 1, name: "frequency", value: 880, microseconds: 1000n });
    }).toThrow(new ModuleError("engine_change returned 2, not 1 (succeeded) or 0 (refused)"));
  });

  test("dies on an explanation of a refused change outside the module memory, naming it", () => {
    const functions = engineFunctions().map((func) =>
      func.name === "engine_change" ? { ...func, body: { i32: 0 } } : func.name === "engine_param" ? { ...func, body: { i32: 7 } } : func.name === "engine_message_ptr" ? { ...func, body: { i32: 65_535 } } : func.name === "engine_message_len" ? { ...func, body: { i32: 3 } } : func,
    );
    const instance = new CountedInstance(countedModule(handMadeBytes({ memory: true, functions })));
    instance.load(SINE_PATCH, 48_000, "binary64-as-binary32");
    expect(() => {
      instance.ramp({ box: 1, name: "frequency", value: 880, microseconds: 1000n });
    }).toThrow(new ModuleError("engine_message_ptr returned 65535 and engine_message_len 3: an explanation outside the memory"));
  });

  test("loads only a sample rate the C interface carries, refused as WasmEngine.create refuses it, before the module sees it", () => {
    // engine_input and engine_load trap: reaching either is a trap, never the refusal.
    const functions = engineFunctions().map((func) => (func.name === "engine_input" || func.name === "engine_load" ? { ...func, body: "trap" as const } : func));
    const instance = new CountedInstance(countedModule(handMadeBytes({ memory: true, functions })));
    for (const rate of [48_000.5, 2 ** 32 + 8000, -1]) {
      const refused = new RangeError(`the sample rate must be a whole number of hertz, not ${String(rate)}`);
      expect(() => instance.load(SINE_PATCH, rate, "binary64-as-binary32")).toThrow(refused);
      expect(() => WasmEngine.create(counted(), SINE_PATCH, rate, "binary64-as-binary32")).toThrow(refused);
    }
  });

  test("refuses a patch with the engine's words", () => {
    const instance = new CountedInstance(counted());
    expect(() => instance.load(UNKNOWN_BOX, 48_000, "binary64-as-binary32")).toThrow(new CountError('the engine refused the patch: box 1: unknown box type "nope~"'));
    expect(() => instance.load(SINE_PATCH, 7, "binary64-as-binary32")).toThrow(new CountError("the engine refused the patch: invalid sample rate: 7 Hz (supported: 8000 to 384000 Hz)"));
  });

  test("refuses a module without its counter or memory, of another interface, without a function or with another arity (read as the engine reads them), or whose counter is not an i64", () => {
    const version = { params: 0, result: true, locals: [0x00], code: [0x41, 0x86, 0x80, 0xe4, 0x82, 0x05, 0x0b], exported: "engine_abi_version" };
    const other = { ...version, code: [0x41, 0x87, 0x80, 0xe4, 0x82, 0x05, 0x0b] };
    const counter = (kind: readonly number[]): readonly (readonly [string, number, number])[] => [
      ["memory", 0x02, 0],
      ["instructions", kind[0] ?? 0, 0],
    ];
    const i64 = [0x7e, 0x01, 0x42, 0x00, 0x0b];
    const module = (functions: readonly (typeof version)[], globals: readonly (readonly number[])[], exports: readonly (readonly [string, number, number])[]): WebAssembly.Module =>
      new WebAssembly.Module(assemble({ functions, globals, exports }));
    expect(() => new CountedInstance(module([version], [i64], [["memory", 0x02, 0]]))).toThrow(new CountError('the module does not export its counter "instructions"'));
    expect(() => new CountedInstance(module([version], [i64], [["instructions", 0x03, 0]]))).toThrow(new ModuleError("no memory"));
    expect(() => new CountedInstance(module([other], [i64], counter([0x03])))).toThrow(new ModuleError("interface 0x50590007, expected 0x50590006"));
    expect(() => new CountedInstance(module([version], [i64], counter([0x03])))).toThrow(new ModuleError("no function engine_input"));
    const arities: Readonly<Record<string, number>> = {
      engine_input: 1,
      engine_load: 2,
      engine_message_ptr: 0,
      engine_message_len: 0,
      engine_channels: 0,
      engine_block_size: 0,
      engine_process: 0,
      engine_max_patch_bytes: 0,
      engine_subnormals: 0,
      engine_replaced: 0,
      engine_output: 7,
      engine_limiter: 4,
      engine_protect: 1,
      engine_latency: 0,
      engine_lookahead_pending: 0,
      engine_param: 1,
      engine_change: 5,
    };
    const stubbed = (arity: (name: string, expected: number) => number): (typeof version)[] =>
      Object.entries(arities).map(([name, expected]) => ({ params: arity(name, expected), result: true, locals: [0x00], code: [0x41, 0x01, 0x0b], exported: name }));
    const stubs = stubbed((_name, expected) => expected);
    expect(() => new CountedInstance(module([version, ...stubbed((name, expected) => (name === "engine_load" ? 1 : expected))], [i64], counter([0x03])))).toThrow(
      new ModuleError("engine_load takes 1 argument(s), expected 2"),
    );
    expect(() => new CountedInstance(module([version, ...stubbed((name, expected) => (name === "engine_process" ? 1 : expected))], [i64], counter([0x03])))).toThrow(
      new ModuleError("engine_process takes 1 argument(s), expected 0"),
    );
    for (const [result, unsigned] of [[2, 2], [-1, 0xff_ff_ff_ff]] as const) {
      // The patch's 230 bytes fit the longest patch this module reads, 1000 (i32.const 1000).
      const loading = stubs.map((stub) =>
        stub.exported === "engine_load" ? { ...stub, code: [0x41, result & 0x7f, 0x0b] } : stub.exported === "engine_max_patch_bytes" ? { ...stub, code: [0x41, 0xe8, 0x07, 0x0b] } : stub,
      );
      expect(() => new CountedInstance(module([version, ...loading], [i64], counter([0x03]))).load(SINE_PATCH, 48_000, "binary64-as-binary32")).toThrow(
        new ModuleError(`engine_load returned ${String(unsigned)}, not 1 (succeeded) or 0 (refused)`),
      );
    }
    const wrong = new CountedInstance(module([version, ...stubs], [I32_GLOBAL], counter([0x03])));
    expect(() => wrong.process(1)).toThrow(new CountError('the counter "instructions" is not an i64'));
  });

  test("names itself", () => {
    expect(new CountError("x").name).toBe("CountError");
  });
});
