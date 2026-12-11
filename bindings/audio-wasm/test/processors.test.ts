import { afterEach, beforeAll, describe, expect, test, vi } from "vitest";
import { DEFAULT_LIMITER, type LimiterSettings, type Output, PROTECTED_OUTPUT, RAW_OUTPUT, WasmEngine, givenAsBinary32 } from "../ts/engine.ts";
import { ENGINE_PROCESSOR, FAILED_MARKER, MARKER_PERIOD, SOURCE_STOPPED, TAP_PROCESSOR } from "../ts/protocol.ts";
import { Counted, created } from "./counted.ts";
import { engineFunctions, FULL_SCALE_PEAK, handMadeBytes, type EngineFunction, LIVE_VECTOR, PRECISION_NAMES, READY, SAMPLE_RATES, SILENT_PATCH, SINE_PATCH, UNKNOWN_BOX, wasmBytes } from "./fixtures.ts";
import { loadProcessors, processorClass, type Processor, type ProcessorClass } from "./worklet.ts";

/** The sample rate of the fake worklet scope, in hertz, restored after a test changes it. */
const RATE = 48_000;

/** 10^(-1/20), the default ceiling of -1 dBTP as an amplitude, computed apart. */
const CEILING = 0.891_250_938_133_745_6;

/** The processor classes registered by the worklet module, by name, filled when it is imported. */
let registered: ReadonlyMap<string, ProcessorClass> = new Map();

beforeAll(async () => {
  registered = await loadProcessors(RATE);
});

// Restored whether the test passed or not: a failing test must not change the rate of the next ones.
afterEach(() => {
  vi.stubGlobal("sampleRate", RATE);
});

/** The registered processor class of this name. */
function processor(name: string): ProcessorClass {
  return processorClass(registered, name);
}

describe("engine processor", () => {
  test("is registered under its name", () => {
    expect([...registered.keys()]).toStrictEqual([ENGINE_PROCESSOR, TAP_PROCESSOR]);
  });

  test.each(SAMPLE_RATES)("renders the patch at the rate of the worklet: %i Hz", (rate) => {
    // The worklet's global sampleRate, never a default: each rate gives other samples.
    vi.stubGlobal("sampleRate", rate);
    const Engine = processor(ENGINE_PROCESSOR);
    const node = new Engine({ processorOptions: { wasm: wasmBytes(), patch: SINE_PATCH, marker: false, precision: "binary64", output: RAW_OUTPUT } });
    const outputs = [[new Float32Array(128), new Float32Array(128)]];
    expect(node.process([], outputs)).toBe(true);
    const expected = [new Float32Array(128), new Float32Array(128)];
    WasmEngine.create(new WebAssembly.Module(wasmBytes()), SINE_PATCH, rate, "binary64-as-binary32").render(expected);
    expect(outputs[0]).toStrictEqual(expected);
    const other = [new Float32Array(128), new Float32Array(128)];
    WasmEngine.create(new WebAssembly.Module(wasmBytes()), SINE_PATCH, rate === 48_000 ? 44_100 : 48_000, "binary64-as-binary32").render(other);
    expect(outputs[0]).not.toStrictEqual(other);
  });

  test.each(PRECISION_NAMES)("computes in the precision of its options, %s, given as binary32", (precision) => {
    const Engine = processor(ENGINE_PROCESSOR);
    const node = new Engine({ processorOptions: { wasm: wasmBytes(), patch: SINE_PATCH, marker: false, precision, output: RAW_OUTPUT } });
    const outputs = [[new Float32Array(128), new Float32Array(128)]];
    expect(node.process([], outputs)).toBe(true);
    const expected = [new Float32Array(128), new Float32Array(128)];
    WasmEngine.create(new WebAssembly.Module(wasmBytes()), SINE_PATCH, RATE, givenAsBinary32(precision)).render(expected);
    expect(outputs[0]).toStrictEqual(expected);
    const other = [new Float32Array(128), new Float32Array(128)];
    WasmEngine.create(new WebAssembly.Module(wasmBytes()), SINE_PATCH, RATE, precision === "binary64" ? "binary32" : "binary64-as-binary32").render(other);
    expect(outputs[0]).not.toStrictEqual(other);
  });

  test("leaves the one silent channel of a patch without output alone, without a marker", () => {
    const Engine = processor(ENGINE_PROCESSOR);
    const node = new Engine({ processorOptions: { wasm: wasmBytes(), patch: SILENT_PATCH, marker: false, precision: "binary64", output: RAW_OUTPUT } });
    const outputs = [[new Float32Array(128)]];
    expect(node.process([], outputs)).toBe(true);
    expect(outputs[0]?.[0]).toStrictEqual(new Float32Array(128));
  });

  test("keeps running with no output", () => {
    const Engine = processor(ENGINE_PROCESSOR);
    const node = new Engine({ processorOptions: { wasm: wasmBytes(), patch: SINE_PATCH, marker: false, precision: "binary64", output: RAW_OUTPUT } });
    expect(node.process([], [])).toBe(true);
  });

  test("counts every frame it renders on the channel after the patch channels", () => {
    const Engine = processor(ENGINE_PROCESSOR);
    const node = new Engine({ processorOptions: { wasm: wasmBytes(), patch: SINE_PATCH, marker: true, precision: "binary64", output: RAW_OUTPUT } });
    const outputs = [[new Float32Array(128), new Float32Array(128), new Float32Array(128)]];
    expect(node.process([], outputs)).toBe(true);
    const expected = [new Float32Array(256), new Float32Array(256)];
    WasmEngine.create(new WebAssembly.Module(wasmBytes()), SINE_PATCH, RATE, "binary64-as-binary32").render(expected);
    expect(outputs[0]?.slice(0, 2)).toStrictEqual(expected.map((channel) => channel.subarray(0, 128)));
    expect(outputs[0]?.[2]).toStrictEqual(Float32Array.from({ length: 128 }, (_empty, frame) => frame + 1));
    expect(node.process([], outputs)).toBe(true);
    expect(outputs[0]?.[2]).toStrictEqual(Float32Array.from({ length: 128 }, (_empty, frame) => frame + 129));
    // Without room for the marker (a host giving fewer channels), it renders the same
    // samples, and keeps counting.
    const fewer = [[new Float32Array(128), new Float32Array(128)]];
    expect(node.process([], fewer)).toBe(true);
    const later = [new Float32Array(384), new Float32Array(384)];
    WasmEngine.create(new WebAssembly.Module(wasmBytes()), SINE_PATCH, RATE, "binary64-as-binary32").render(later);
    expect(fewer[0]).toStrictEqual(later.map((channel) => channel.slice(256, 384)));
    expect(node.process([], [])).toBe(true);
    expect(node.process([], outputs)).toBe(true);
    expect(outputs[0]?.[2]).toStrictEqual(Float32Array.from({ length: 128 }, (_empty, frame) => frame + 385));
  });

  // 2^24 frames through the processor, which Stryker instruments: a fixed amount of work
  // (the period of the marker is the point), which took 0.5 to 1 s plain on a loaded
  // 10-core Mac, alone or beside the package's other files, and several times that
  // instrumented on a loaded machine (Vitest's default is 5 s). 60 s leaves a margin of
  // 60 times the slowest plain run.
  test("counts from 1 again after 2^24 frames, the largest count a float holds exactly", () => {
    const Engine = processor(ENGINE_PROCESSOR);
    const node = new Engine({ processorOptions: { wasm: wasmBytes(), patch: SILENT_PATCH, marker: true, precision: "binary64", output: RAW_OUTPUT } });
    // A patch without output: the marker is its first channel. 4096 quanta of 4096 frames reach 2^24.
    const outputs = [[new Float32Array(4096)]];
    for (let quantum = 1; quantum < 4096; quantum += 1) {
      node.process([], outputs);
    }
    expect(MARKER_PERIOD).toBe(2 ** 24);
    expect(outputs[0]?.[0]?.at(-1)).toBe(2 ** 24 - 4096);
    node.process([], [[new Float32Array(4095)]]);
    node.process([], outputs);
    expect(Array.from(outputs[0]?.[0]?.subarray(0, 3) ?? [])).toStrictEqual([2 ** 24, 1, 2]);
    expect(outputs[0]?.[0]?.at(-1)).toBe(4095);
  }, 60_000);

  test("creates one view per patch channel at its first quantum, a known deviation, then none", () => {
    // Recorded in CLAUDE.md: the first quantum on the audio thread creates the views of
    // the first block, which a garbage collection count cannot see (they are kept).
    const Engine = processor(ENGINE_PROCESSOR);
    const original = Float32Array;
    vi.stubGlobal("Float32Array", Counted);
    try {
      const node = new Engine({ processorOptions: { wasm: wasmBytes(), patch: SINE_PATCH, marker: true, precision: "binary64", output: RAW_OUTPUT } });
      const outputs = [[new Float32Array(128), new Float32Array(128), new Float32Array(128)]];
      expect(
        created(() => {
          node.process([], outputs);
        }),
      ).toBe(2);
      expect(
        created(() => {
          for (let quantum = 0; quantum < 100; quantum += 1) {
            node.process([], outputs);
          }
        }),
      ).toBe(0);
    } finally {
      vi.stubGlobal("Float32Array", original);
    }
  });

  test("tells the main thread it is ready", () => {
    const Engine = processor(ENGINE_PROCESSOR);
    const node = new Engine({ processorOptions: { wasm: wasmBytes(), patch: SINE_PATCH, marker: false, precision: "binary64", output: RAW_OUTPUT } });
    expect(node.port.posted).toStrictEqual([READY]);
  });

  test("tells the main thread what the module observed of subnormals on its thread", () => {
    // A module observing code 0b1001: binary32 operands and binary64 results kept, the rest flushed.
    const functions = engineFunctions({ engine_subnormals: { i32: 0b1001 } });
    const node = new (processor(ENGINE_PROCESSOR))({ processorOptions: { wasm: handMadeBytes({ memory: true, functions }).buffer, patch: SINE_PATCH, marker: false, precision: "binary64", output: RAW_OUTPUT } });
    expect(node.port.posted).toStrictEqual([
      { type: "ready", subnormals: { binary32: { operands: true, results: false }, binary64: { operands: false, results: true } } },
    ]);
  });

  test("reports invalid options, then outputs silence and stops", () => {
    const Engine = processor(ENGINE_PROCESSOR);
    const node = new Engine({});
    expect(node.port.posted).toStrictEqual([{ type: "failed", message: "OptionsError: invalid processor options: not an object" }]);
    const outputs = [[new Float32Array(4).fill(9)]];
    expect(node.process([], outputs)).toBe(false);
    expect(outputs[0]?.[0]).toStrictEqual(new Float32Array(4).fill(9));
  });

  test("reports the explanation of a rejected patch, as bytes", () => {
    const Engine = processor(ENGINE_PROCESSOR);
    const node = new Engine({ processorOptions: { wasm: wasmBytes(), patch: UNKNOWN_BOX, marker: false, precision: "binary64", output: RAW_OUTPUT } });
    const [message] = node.port.posted;
    expect(message).toMatchObject({ type: "rejected" });
    const detail: unknown = typeof message === "object" && message !== null ? Reflect.get(message, "detail") : undefined;
    expect(detail instanceof Uint8Array ? new TextDecoder().decode(detail) : detail).toBe('box 1: unknown box type "nope~"');
  });

  test("reports a failure while rendering once, then stops", () => {
    const Engine = processor(ENGINE_PROCESSOR);
    const node = new Engine({ processorOptions: { wasm: wasmBytes(), patch: SINE_PATCH, marker: false, precision: "binary64", output: RAW_OUTPUT } });
    // Outputs of different lengths make the engine refuse to render.
    expect(node.process([], [[new Float32Array(2), new Float32Array(3)]])).toBe(false);
    expect(node.port.posted).toStrictEqual([
      READY,
      { type: "failed", message: "RangeError: every output must have the same length: 3 instead of 2" },
    ]);
    expect(node.process([], [[new Float32Array(2)]])).toBe(false);
    expect(node.port.posted).toHaveLength(2);
  });
});

describe("engine processor reports of replaced samples", () => {
  /**
   * The bytes of an engine module of one channel whose blocks sit at address 0, whose
   * output stage reports a replaced count of 1, 2, 3… at each call of `engine_replaced`, its first sample at
   * frame 2^32 + 5 of channel 2; or, with `count` 0, nothing replaced.
   */
  function replacing(count: "counting" | 0): ArrayBuffer {
    const report = count === 0 ? { report: [0, 5, 1, 2] as const } : { countingReport: [5, 1, 2] as const };
    return handMadeBytes({ memory: true, functions: engineFunctions({ engine_process: { i32: 0 }, engine_replaced: report }) }).buffer;
  }

  test("tells nothing while nothing is replaced", () => {
    // The override took effect: the module's report holds the words written for it, never the
    // default's zeros, which would also tell nothing.
    const { exports } = new WebAssembly.Instance(new WebAssembly.Module(replacing(0)), {});
    const report = exports["engine_replaced"];
    const memory = exports["memory"];
    const at: unknown = typeof report === "function" ? Reflect.apply(report, undefined, []) : null;
    expect(typeof at === "number" && memory instanceof WebAssembly.Memory ? [...new Uint32Array(memory.buffer, at, 4)] : null).toStrictEqual([0, 5, 1, 2]);
    const node = new (processor(ENGINE_PROCESSOR))({ processorOptions: { wasm: replacing(0), patch: SINE_PATCH, marker: false, precision: "binary64", output: RAW_OUTPUT } });
    for (let quantum = 0; quantum !== 4; quantum += 1) {
      expect(node.process([], [[new Float32Array(128)]])).toBe(true);
    }
    expect(node.port.posted).toStrictEqual([READY]);
  });

  test("tells the first replacement at once, then more at most once per REPLACED_REPORT_SECONDS", () => {
    // Two quanta of 128 frames per second: the interval is two quanta.
    vi.stubGlobal("sampleRate", 256);
    const node = new (processor(ENGINE_PROCESSOR))({ processorOptions: { wasm: replacing("counting"), patch: SINE_PATCH, marker: false, precision: "binary64", output: RAW_OUTPUT } });
    const first = { frame: 2 ** 32 + 5, channel: 2 };
    // Each call counts on: the processor reads the count once per quantum (1, then 3, then 4),
    // and the first sample once more when it tells (2, then 5).
    expect(node.process([], [[new Float32Array(128)]])).toBe(true);
    expect(node.port.posted).toStrictEqual([READY, { type: "replaced", replaced: { count: 1, first } }]);
    expect(node.process([], [[new Float32Array(128)]])).toBe(true);
    expect(node.port.posted).toHaveLength(2);
    expect(node.process([], [[new Float32Array(128)]])).toBe(true);
    expect(node.port.posted).toStrictEqual([READY, { type: "replaced", replaced: { count: 1, first } }, { type: "replaced", replaced: { count: 4, first } }]);
  });
});

describe("engine processor output stage", () => {
  /** An engine processor running the sine through `output`. */
  function engine(output: unknown): Processor {
    const Engine = processor(ENGINE_PROCESSOR);
    return new Engine({ processorOptions: { wasm: wasmBytes(), patch: SINE_PATCH, marker: false, precision: "binary32", output } });
  }

  /** An engine created directly with the sine through `output`, as the processor of {@link engine} creates its own: the reference its output is compared with. */
  function direct(output: Output): WasmEngine<Float32Array> {
    return WasmEngine.create(new WebAssembly.Module(wasmBytes()), SINE_PATCH, RATE, "binary32", output);
  }

  /** The bits of `samples`. */
  function bits(samples: Float32Array): Uint32Array {
    return new Uint32Array(samples.buffer);
  }

  /**
   * Renders `quanta` render quanta of `node` and of `reference`, and expects the same bits on
   * both channels, quantum by quantum, so that a failure stops at the first quantum that
   * differs and shows only its samples: a stage silenced, lost or set otherwise fails, where
   * a bound from above alone would pass it. Returns the first channel of `node`.
   */
  function sameAs(node: Processor, reference: WasmEngine<Float32Array>, quanta: number): Float32Array {
    const first = new Float32Array(128 * quanta);
    for (let quantum = 0; quantum < quanta; quantum += 1) {
      const outputs = [new Float32Array(128), new Float32Array(128)];
      expect(node.process([], [outputs])).toBe(true);
      const expected = [new Float32Array(128), new Float32Array(128)];
      reference.render(expected);
      expect(outputs.map(bits), `quantum ${String(quantum)}`).toStrictEqual(expected.map(bits));
      first.set(outputs[0] ?? [], 128 * quantum);
    }
    return first;
  }

  /** The largest magnitude of `samples`. */
  function peak(samples: Float32Array): number {
    return Math.max(...Array.from(samples, Math.abs));
  }

  test("creates the engine with the output stage of its options, delayed by its latency", () => {
    const first = sameAs(engine(PROTECTED_OUTPUT), direct(PROTECTED_OUTPUT), 402);
    // 5 ms at 48 kHz and the precise detector's 16 frames.
    expect(Array.from(first.subarray(0, 256)).filter((sample) => sample !== 0)).toStrictEqual([]);
    expect(first[257]).not.toBe(0);
    expect(peak(first)).toBeLessThanOrEqual(CEILING);
  });

  test("applies the commands of the main thread, telling nothing on success", () => {
    const switchable = { ...PROTECTED_OUTPUT, mode: "switchable" } as const;
    const node = engine(switchable);
    const reference = direct(switchable);
    expect(node.port.posted).toStrictEqual([READY]);
    // Set before the first quantum, at rest: 1 ms taken on its first frame, the samples
    // compared across the switch, then told applied (below).
    const settings = { ceiling: -6, lookahead: 1, release: 50, adaptivity: 0 };
    node.port.onmessage?.({ data: { type: "protect", protect: true } });
    reference.setProtected(true);
    node.port.onmessage?.({ data: { type: "limiter", settings } });
    reference.setLimiter(settings);
    // A second of crossfade toward protected, 375 quanta at 48 kHz, then protected.
    sameAs(node, reference, 400);
    expect(peak(sameAs(node, reference, 400))).toBeLessThanOrEqual(10 ** (-6 / 20));
    node.port.onmessage?.({ data: { type: "protect", protect: false } });
    reference.setProtected(false);
    expect(peak(sameAs(node, reference, 400))).toBeGreaterThanOrEqual(FULL_SCALE_PEAK);
    expect(node.port.posted).toStrictEqual([READY, { type: "lookaheadApplied", lookahead: 1 }]);
  });

  test("tells a refused command back as bytes, and renders on", () => {
    const node = engine(RAW_OUTPUT);
    node.port.onmessage?.({ data: { type: "protect", protect: true } });
    expect(node.port.posted).toStrictEqual([READY, { type: "refused", detail: new TextEncoder().encode("the output stage is raw: it has no limiter to set") }]);
    expect(peak(sameAs(node, direct(RAW_OUTPUT), 4))).toBeGreaterThan(0.1);
  });

  test("tells a protected stage's refusal to go raw back, and renders on protected", () => {
    const node = engine(PROTECTED_OUTPUT);
    node.port.onmessage?.({ data: { type: "protect", protect: false } });
    expect(node.port.posted).toStrictEqual([READY, { type: "refused", detail: new TextEncoder().encode("the output stage is protected: only a switchable stage is switched to raw") }]);
    expect(peak(sameAs(node, direct(PROTECTED_OUTPUT), 400))).toBeLessThanOrEqual(CEILING);
  });

  test("tells a malformed command back as its own kind, apart from the engine's refusals, and renders on with the settings it had", () => {
    const node = engine(PROTECTED_OUTPUT);
    const reference = direct(PROTECTED_OUTPUT);
    const malformed = [
      [{ type: "mute" }, "unknown command"],
      [null, "not an object"],
      [{ type: "limiter", settings: { ceiling: "-6", lookahead: 1, release: 50, adaptivity: 0 } }, "limiter ceiling is not a number"],
      [{ type: "protect", protect: 1 }, "protect is not a boolean"],
    ] as const;
    for (const [data] of malformed) {
      node.port.onmessage?.({ data });
    }
    expect(node.port.posted).toStrictEqual([READY, ...malformed.map(([, detail]) => ({ type: "malformed", detail }))]);
    // Still protected at the default ceiling, and still taking commands.
    expect(peak(sameAs(node, reference, 400))).toBeLessThanOrEqual(CEILING);
    const settings = { ceiling: -6, lookahead: 1, release: 50, adaptivity: 0 };
    node.port.onmessage?.({ data: { type: "limiter", settings } });
    reference.setLimiter(settings);
    // Ten quanta to settle: the samples limited before the command leave the stage's latency.
    sameAs(node, reference, 10);
    expect(peak(sameAs(node, reference, 400))).toBeLessThanOrEqual(10 ** (-6 / 20));
    expect(node.port.posted).toHaveLength(1 + malformed.length);
  });
});

describe("engine processor messages of a lookahead applied", () => {
  /** An engine processor running the sine through `output`. */
  function engine(output: unknown): Processor {
    const Engine = processor(ENGINE_PROCESSOR);
    return new Engine({ processorOptions: { wasm: wasmBytes(), patch: SINE_PATCH, marker: false, precision: "binary32", output } });
  }

  /** Renders `quanta` render quanta of `node`, each expected to succeed. */
  function rendered(node: Processor, quanta: number): void {
    for (let quantum = 0; quantum !== quanta; quantum += 1) {
      expect(node.process([], [[new Float32Array(128), new Float32Array(128)]])).toBe(true);
    }
  }

  /** The settings of the default limiter at `lookahead` milliseconds. */
  const at = (lookahead: number): LimiterSettings => ({ ...DEFAULT_LIMITER, lookahead });

  test("tells a lookahead set at rest applied after the quantum that takes it, then nothing more", () => {
    const node = engine(PROTECTED_OUTPUT);
    node.port.onmessage?.({ data: { type: "limiter", settings: at(5) } });
    expect(node.port.posted).toStrictEqual([READY]);
    rendered(node, 1);
    expect(node.port.posted).toStrictEqual([READY, { type: "lookaheadApplied", lookahead: 5 }]);
    rendered(node, 10);
    expect(node.port.posted).toHaveLength(2);
  });

  test("tells a lookahead set while it limits nothing while pending, and applied when set back", () => {
    const node = engine(PROTECTED_OUTPUT);
    // The full-scale sine over the -1 dBTP ceiling: limited from its first quanta on.
    rendered(node, 10);
    node.port.onmessage?.({ data: { type: "limiter", settings: at(5) } });
    rendered(node, 50);
    expect(node.port.posted).toStrictEqual([READY]);
    node.port.onmessage?.({ data: { type: "limiter", settings: at(1.5) } });
    expect(node.port.posted).toStrictEqual([READY, { type: "lookaheadApplied", lookahead: 1.5 }]);
    rendered(node, 10);
    expect(node.port.posted).toHaveLength(2);
  });

  test("tells a lookahead set while it limits applied once, after the quantum of the rest that follows its limiting, a refused command between", () => {
    // The live vector's patch, a sine of 3999 Hz at 8 kHz whose samples beat, above a tenth
    // of full scale from frame 128 to 3,872 of every 4,000, through BS.1770's detector:
    // limited under -20 dBTP, not under 0.
    vi.stubGlobal("sampleRate", 8_000);
    const Engine = processor(ENGINE_PROCESSOR);
    const limiter = { ceiling: -20, lookahead: 1.5, release: 10, adaptivity: 0.5 };
    const output = { mode: "protected", maximumLookahead: 5, detector: "standard", limiter };
    const node = new Engine({ processorOptions: { wasm: wasmBytes(), patch: LIVE_VECTOR.patch, marker: false, precision: "binary32", output } });
    const applied = (): unknown[] => node.port.posted.filter((message) => Reflect.get(Object(message), "type") === "lookaheadApplied");
    rendered(node, 3);
    // Set while it limits: pending, nothing told.
    node.port.onmessage?.({ data: { type: "limiter", settings: { ...limiter, lookahead: 2 } } });
    rendered(node, 2);
    // A refused command (a lookahead above the maximum) keeps it pending.
    node.port.onmessage?.({ data: { type: "limiter", settings: { ...limiter, lookahead: 6 } } });
    rendered(node, 5);
    expect(applied()).toStrictEqual([]);
    // The ceiling raised over the signal at frame 1,280 (quantum 10), its last need on the
    // frame before: the rest comes `K + 1` frames after, `K = 5,718` for 10 ms at 8 kHz
    // (`round(71/c) + 2`, `c = 1 - e^(-1/80)`, computed apart), on frame 6,998, in quantum 54.
    node.port.onmessage?.({ data: { type: "limiter", settings: { ...limiter, ceiling: 0, lookahead: 2 } } });
    rendered(node, 44);
    expect(applied()).toStrictEqual([]);
    rendered(node, 1);
    expect(applied()).toStrictEqual([{ type: "lookaheadApplied", lookahead: 2 }]);
    rendered(node, 10);
    expect(applied()).toHaveLength(1);
  });

  test("tells nothing for a command that keeps the lookahead asked for, and applied at once for one of the same frames", () => {
    const node = engine(PROTECTED_OUTPUT);
    rendered(node, 10);
    // A ceiling changed, the lookahead kept: nothing to tell.
    node.port.onmessage?.({ data: { type: "limiter", settings: { ...DEFAULT_LIMITER, ceiling: -3 } } });
    rendered(node, 2);
    expect(node.port.posted).toStrictEqual([READY]);
    // 1.501 ms, 72 frames at 48 kHz as 1.5 ms: in force at once, told at once.
    node.port.onmessage?.({ data: { type: "limiter", settings: at(1.501) } });
    expect(node.port.posted).toStrictEqual([READY, { type: "lookaheadApplied", lookahead: 1.501 }]);
    rendered(node, 2);
    expect(node.port.posted).toHaveLength(2);
  });

  test("tells nothing for a refused command, nor through a raw stage", () => {
    const node = engine(PROTECTED_OUTPUT);
    node.port.onmessage?.({ data: { type: "limiter", settings: at(6) } });
    rendered(node, 2);
    expect(node.port.posted.filter((message) => Reflect.get(Object(message), "type") === "lookaheadApplied")).toStrictEqual([]);
    const raw = engine(RAW_OUTPUT);
    raw.port.onmessage?.({ data: { type: "limiter", settings: at(5) } });
    rendered(raw, 2);
    expect(raw.port.posted.filter((message) => Reflect.get(Object(message), "type") === "lookaheadApplied")).toStrictEqual([]);
  });
});

describe("engine processor commands to a module that breaks the interface", () => {
  test("stops on a module error of a live setting, as on a failure while rendering, then ignores every command", () => {
    const functions = engineFunctions({ engine_limiter: { i32: 2 } });
    // Built raw: the module is asked nothing about its stage until the command.
    const node = new (processor(ENGINE_PROCESSOR))({ processorOptions: { wasm: handMadeBytes({ memory: true, functions }).buffer, patch: SINE_PATCH, marker: false, precision: "binary64", output: RAW_OUTPUT } });
    node.port.onmessage?.({ data: { type: "limiter", settings: { ceiling: -6, lookahead: 1, release: 50, adaptivity: 0 } } });
    expect(node.port.posted).toStrictEqual([READY, { type: "failed", message: "ModuleError: not an engine module: engine_limiter returned 2, not 1 (succeeded) or 0 (refused)" }]);
    expect(node.process([], [[new Float32Array(128)]])).toBe(false);
    node.port.onmessage?.({ data: { type: "mute" } });
    node.port.onmessage?.({ data: { type: "protect", protect: true } });
    expect(node.port.posted).toHaveLength(2);
  });
});

describe("engine processor failure mark", () => {
  /** Three channels of 4 frames, each filled with 9: what a mark changes shows. */
  const filled = (): Float32Array[][] => [[new Float32Array(4).fill(9), new Float32Array(4).fill(9), new Float32Array(4).fill(9)]];

  /** A processor that failed one way, with or without a marker, the type of the message it posted, and the outputs of the quantum it failed in, if it failed while rendering. */
  const FAILURES: Readonly<Record<"at its load" | "while rendering" | "on a live setting", (marker: boolean) => { readonly node: Processor; readonly type: string; readonly failedIn?: Float32Array[][] }>> = {
    "at its load": (marker) => ({ node: new (processor(ENGINE_PROCESSOR))({ processorOptions: { wasm: wasmBytes(), patch: UNKNOWN_BOX, marker, precision: "binary64", output: RAW_OUTPUT } }), type: "rejected" }),
    "while rendering": (marker) => {
      const node = new (processor(ENGINE_PROCESSOR))({ processorOptions: { wasm: wasmBytes(), patch: SINE_PATCH, marker, precision: "binary64", output: RAW_OUTPUT } });
      // Outputs of different lengths make the engine refuse to render.
      const failedIn = [[new Float32Array(2), new Float32Array(3).fill(9)]];
      expect(node.process([], failedIn)).toBe(false);
      return { node, type: "failed", failedIn };
    },
    "on a live setting": (marker) => {
      const functions = engineFunctions({ engine_limiter: { i32: 2 } });
      const node = new (processor(ENGINE_PROCESSOR))({ processorOptions: { wasm: handMadeBytes({ memory: true, functions }).buffer, patch: SINE_PATCH, marker, precision: "binary64", output: RAW_OUTPUT } });
      node.port.onmessage?.({ data: { type: "limiter", settings: { ceiling: -6, lookahead: 1, release: 50, adaptivity: 0 } } });
      return { node, type: "failed" };
    },
  };

  test.each(Object.entries(FAILURES))("marks a failure %s over its next quantum's marker channel, once, after posting why", (_how, fail) => {
    const { node, type, failedIn } = fail(true);
    const failure = node.port.posted.at(-1);
    expect(Reflect.get(Object(failure), "type")).toBe(type);
    if (failedIn === undefined) {
      // Failed outside a quantum: the next one marks it, its other channels left as they were.
      const outputs = filled();
      expect(node.process([], outputs)).toBe(false);
      expect(outputs[0]).toStrictEqual([new Float32Array(4).fill(9), new Float32Array(4).fill(9), new Float32Array(4).fill(FAILED_MARKER)]);
    } else {
      // Failed in a quantum: that one marks it, on its last channel.
      expect(failedIn[0]?.[1]).toStrictEqual(new Float32Array(3).fill(FAILED_MARKER));
    }
    // Marked once, and nothing more posted.
    const later = filled();
    expect(node.process([], later)).toBe(false);
    expect(later).toStrictEqual(filled());
    expect(node.port.posted.at(-1)).toBe(failure);
  });

  test.each(Object.entries(FAILURES))("marks nothing for a failure %s without a marker", (_how, fail) => {
    const { node, failedIn } = fail(false);
    if (failedIn !== undefined) {
      expect(failedIn[0]?.[1]).toStrictEqual(new Float32Array(3).fill(9));
    }
    const outputs = filled();
    expect(node.process([], outputs)).toBe(false);
    expect(outputs).toStrictEqual(filled());
  });

  test.each(Object.entries(FAILURES))("marks a failure %s over no channel when the next quantum has no output, and stops", (_how, fail) => {
    const { node } = fail(true);
    expect(node.process([], [])).toBe(false);
    // Nothing more to mark: a later quantum is left as it was.
    const later = filled();
    expect(node.process([], later)).toBe(false);
    expect(later).toStrictEqual(filled());
  });

  test("marks nothing while it renders, and is no count", () => {
    expect(FAILED_MARKER).toBe(-1);
    // Every count of the marker is from 1: the mark is none of them.
    expect(FAILED_MARKER).toBeLessThan(1);
    const node = new (processor(ENGINE_PROCESSOR))({ processorOptions: { wasm: wasmBytes(), patch: SINE_PATCH, marker: true, precision: "binary64", output: RAW_OUTPUT } });
    const outputs = [[new Float32Array(4), new Float32Array(4), new Float32Array(4)]];
    expect(node.process([], outputs)).toBe(true);
    expect(outputs[0]?.[2]).toStrictEqual(new Float32Array([1, 2, 3, 4]));
  });
});

describe("engine processor refusals of its output stage", () => {
  test("keeps the engine's explanation in its failure, decoded without a TextDecoder", () => {
    const Engine = processor(ENGINE_PROCESSOR);
    // As in a worklet scope without one: constructing a TextDecoder fails.
    const decoder = TextDecoder;
    vi.stubGlobal("TextDecoder", function absent() {
      throw new Error("no TextDecoder in this scope");
    });
    let node: Processor;
    try {
      expect(() => new TextDecoder()).toThrow(new Error("no TextDecoder in this scope"));
      node = new Engine({ processorOptions: { wasm: wasmBytes(), patch: SINE_PATCH, marker: false, precision: "binary64", output: { ...PROTECTED_OUTPUT, maximumLookahead: 9 } } });
    } finally {
      vi.stubGlobal("TextDecoder", decoder);
    }
    expect(node.port.posted).toStrictEqual([{ type: "failed", message: "OutputError: the engine refused the output settings: limiter maximum lookahead 9 ms is out of range (0.5 to 5 ms)" }]);
  });

  test("says so when the explanation is not UTF-8, rather than failing to report", () => {
    // engine_output writes the binary32 NaN 0x7f800001 at address 0, bytes 01 00 80 7f (a
    // lone continuation byte), and refuses; its explanation is those four bytes.
    const functions = engineFunctions({ engine_output: "nan", engine_message_ptr: { i32: 0 }, engine_message_len: { i32: 4 } });
    const node = new (processor(ENGINE_PROCESSOR))({ processorOptions: { wasm: handMadeBytes({ memory: true, functions }).buffer, patch: SINE_PATCH, marker: false, precision: "binary64", output: PROTECTED_OUTPUT } });
    expect(node.port.posted).toStrictEqual([{ type: "failed", message: "OutputError: the engine refused the output settings: an explanation that is not UTF-8 (01 00 80 7f)" }]);
  });
});

describe("engine processor traps", () => {
  /** The bytes of an engine module whose `name` export traps. */
  function trapping(name: EngineFunction): ArrayBuffer {
    return handMadeBytes({ memory: true, functions: engineFunctions({ [name]: "trap" }) }).buffer;
  }

  test("reports a trap while loading with the trap itself, the only clue under panic = abort", () => {
    const node = new (processor(ENGINE_PROCESSOR))({ processorOptions: { wasm: trapping("engine_load"), patch: SINE_PATCH, marker: false, precision: "binary64", output: RAW_OUTPUT } });
    expect(node.port.posted).toStrictEqual([{ type: "failed", message: "EngineTrap: the engine module trapped and cannot be used again (RuntimeError: unreachable)" }]);
  });

  test("reports a trap while rendering with the trap itself", () => {
    const node = new (processor(ENGINE_PROCESSOR))({ processorOptions: { wasm: trapping("engine_process"), patch: SINE_PATCH, marker: false, precision: "binary64", output: RAW_OUTPUT } });
    expect(node.process([], [[new Float32Array(128)]])).toBe(false);
    expect(node.port.posted).toStrictEqual([
      READY,
      { type: "failed", message: "EngineTrap: the engine module trapped and cannot be used again (RuntimeError: unreachable)" },
    ]);
  });
});

describe("tap processor", () => {
  test("posts a copy of every input block until told to stop", () => {
    const tap = new (processor(TAP_PROCESSOR))();
    const left = new Float32Array([1, 2]);
    expect(tap.process([[left, new Float32Array([3, 4])]], [])).toBe(true);
    left[0] = 9;
    expect(tap.port.posted).toStrictEqual([[new Float32Array([1, 2]), new Float32Array([3, 4])]]);
    tap.port.onmessage?.({ data: "stop" });
    expect(tap.process([[left]], [])).toBe(false);
    expect(tap.port.posted).toHaveLength(1);
  });

  test("posts once that its source stopped, when its input goes from present to empty", () => {
    const tap = new (processor(TAP_PROCESSOR))();
    const quantum = [new Float32Array([1])];
    expect(tap.process([quantum], [])).toBe(true);
    expect(tap.process([[]], [])).toBe(true);
    expect(tap.process([[]], [])).toBe(true);
    expect(tap.process([], [])).toBe(true);
    expect(tap.port.posted).toStrictEqual([quantum, SOURCE_STOPPED]);
    // A source that starts again, then stops again: told again.
    expect(tap.process([quantum], [])).toBe(true);
    expect(tap.process([], [])).toBe(true);
    expect(tap.port.posted).toStrictEqual([quantum, SOURCE_STOPPED, quantum, SOURCE_STOPPED]);
    // Once told to stop, nothing.
    expect(tap.process([quantum], [])).toBe(true);
    tap.port.onmessage?.({ data: "stop" });
    expect(tap.process([], [])).toBe(false);
    expect(tap.port.posted).toHaveLength(5);
  });

  test("posts nothing without input", () => {
    const tap = new (processor(TAP_PROCESSOR))();
    expect(tap.process([[]], [])).toBe(true);
    expect(tap.process([], [])).toBe(true);
    expect(tap.port.posted).toStrictEqual([]);
  });
});
