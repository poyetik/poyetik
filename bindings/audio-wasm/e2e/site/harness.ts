// Test bench page: drives the built package (dist/) and shows results as text, for the
// end-to-end tests and for Claude in Chrome. This list is the one source of what it takes
// and offers (the package's README points here):
// - `?case=<name>`: the conformance case it renders, `sine-440` when absent;
// - `?precision=<binary64|binary32>`: the precision the engine computes in, binary64 when
//   absent; the render is given as binary32, as Web Audio takes it;
// - `?runs=<n>`: how many times "Time construction" constructs the engine processor, 1 when
//   absent;
// - the buttons "Render offline" (shown in "Offline hash"), "Capture live" ("Live hash"),
//   "Load an invalid patch" (its refusal shown in "Error") and "Time construction"
//   ("Construction times");
// - "Error": why the page could not load, or why the last action failed;
// - `window.timeRendering(patch, rate, precision, blocks, runs)`: the times of rendering a
//   patch (JSON text) on the page's own thread, which the per-box end-to-end benchmarks
//   call (see `timeRendering` below).
// While a button's action runs, every button is disabled and its outputs and the error are
// cleared; a context it opens is closed however it ends, and a live capture shows the
// engine's own failure first (page.ts).
import { WasmEngine } from "../../dist/engine.js";
import { interleave, renderHash, STRICT } from "../../dist/hash.js";
import { DEFAULT_LIMITER, DETECTORS, addProcessors, captureEngine, createEngineNode, givenAsBinary32, loadPatch, parsePrecision, renderOffline, type LoadedPatch, type Precision } from "../../dist/web.js";
import { readCase, type Case as CaseRead } from "./case.ts";
import { fetchOk } from "./fetch.ts";
import { Actions, closing, FirstFailure, liveCapture, showFailure } from "./page.ts";
import { PAGE_CLOCK, coveringRamp, renderBlocks, runsOf, stampRamp, stepper, timeEach, timeRuns, timed, watchedPatch, type RampTo, type StepsTo } from "./timing.ts";

/** The built `AudioWorklet` module that registers the engine and tap processors. */
const PROCESSORS = new URL("../../dist/worklet/processors.js", import.meta.url);

/** The element with this id, of this type. */
function element<T extends HTMLElement>(id: string, type: new () => T): T {
  const found = document.getElementById(id);
  if (!(found instanceof type)) {
    throw new Error(`no ${type.name} #${id}`);
  }
  return found;
}

/** A conformance case, as the page renders it, and the bytes of its patch file. */
interface Case extends CaseRead {
  /** The bytes of the patch file, unchanged. */
  readonly patch: Uint8Array;
}

/** Fetches a conformance case and its patch file, kept byte for byte, the case read as the oracle reads it. */
async function fetchCase(name: string): Promise<Case> {
  const json: unknown = await (await fetchOk(`/conformance/cases/${name}.json`)).json();
  const patch = new Uint8Array(await (await fetchOk(`/conformance/patches/${name}.json`)).arrayBuffer());
  return { ...readCase(json, { limiter: DEFAULT_LIMITER, detectors: DETECTORS }), patch };
}

/** What the page loads before its buttons work. */
interface Loaded {
  /** The bytes of the built engine module, shared by every button. */
  readonly wasm: ArrayBuffer;
  /** The case named by `?case=`. */
  readonly testCase: Case;
  /** The precision named by `?precision=`. */
  readonly precision: Precision;
  /** The case's patch, already validated by the engine at the case's sample rate. */
  readonly loaded: LoadedPatch;
}

/**
 * Loads what the page needs: the module, the case, its precision and its patch. A missing
 * file, an unknown precision or a rejected patch fails the page load.
 */
async function load(): Promise<Loaded> {
  const module = await (await fetchOk(new URL("../../dist/engine.wasm", import.meta.url))).arrayBuffer();
  const asked = await fetchCase(new URLSearchParams(location.search).get("case") ?? "sine-440");
  const chosen = parsePrecision(new URLSearchParams(location.search).get("precision") ?? "binary64");
  if (chosen === undefined) {
    throw new Error(`unknown precision: ${String(new URLSearchParams(location.search).get("precision"))}`);
  }
  return { wasm: module, testCase: asked, precision: chosen, loaded: await loadPatch(module, asked.patch, asked.rate, chosen, asked.output) };
}

/** Where why the page could not load, or why the last action failed, is shown. */
const error = element("error", HTMLOutputElement);
/** What the page loaded; a failed load is shown in {@link error}, then fails the page load. */
const { wasm, testCase, precision, loaded } = await showFailure(load, error);
/** The render format of what the page captures: the precision, given as binary32. */
const format = givenAsBinary32(precision);

/** The actions of the page's buttons: one runs at a time. */
const actions = new Actions(error);

/** Runs `action` when `button` is clicked, as one of {@link actions}, showing its results in the `outputs` named. */
function on(button: string, outputs: readonly string[], action: () => Promise<void>): void {
  const target = element(button, HTMLButtonElement);
  const run = actions.add(
    target,
    outputs.map((id) => element(id, HTMLOutputElement)),
  );
  target.addEventListener("click", () => {
    void run(action);
  });
  target.disabled = false;
}

on("offline", ["offline-hash"], async () => {
  const channels = await renderOffline(loaded, testCase.frames, PROCESSORS);
  element("offline-hash", HTMLOutputElement).value = await renderHash(loaded.rate, loaded.channels, interleave(channels), format, STRICT);
});

on("live", ["live-hash", "live-subnormals"], async () => {
  // Closed however the capture ends: a failed one leaves no context running.
  const channels = await closing(new AudioContext({ sampleRate: loaded.rate }), async (context) => {
    await context.suspend();
    await addProcessors(context, PROCESSORS);
    const failure = new FirstFailure();
    // Nothing is set live: a refusal, which cannot come, would be a failure of the capture.
    const engine = createEngineNode(context, loaded, { onFailure: failure.report, onRefused: failure.report }, true);
    // Shown as soon as the processor is ready; a rejection is liveCapture's to report.
    engine.ready.then(
      (subnormals) => {
        element("live-subnormals", HTMLOutputElement).value = JSON.stringify(subnormals);
      },
      () => undefined,
    );
    return liveCapture(engine.ready, captureEngine(context, engine, testCase.frames), failure, async () => {
      // Silent on the speakers: the graph runs for real, the capture reads the engine output
      // before this gain.
      const mute = new GainNode(context, { gain: 0 });
      engine.node.connect(mute).connect(context.destination);
      await context.resume();
    });
  });
  element("live-hash", HTMLOutputElement).value = await renderHash(loaded.rate, loaded.channels, interleave(channels), format, STRICT);
});

on("invalid", [], async () => {
  await loadPatch(wasm, new TextEncoder().encode('{"format":1,"nodes":[{"id":1,"box":"nope~"}],"connections":[]}'), loaded.rate, precision);
});

/**
 * Times the construction of the engine processor `?runs=` times (once by default), one
 * engine node after the other in one running context: from creating the engine node (copying
 * the module and the patch into its options included) to the processor's `ready` (the
 * module compiled, instantiated, the patch parsed and its plan built, on the audio
 * thread). Shows each time in milliseconds, separated by spaces.
 */
on("construction", ["construction-ms"], async () => {
  const runs = runsOf(location.search);
  await closing(new AudioContext({ sampleRate: loaded.rate }), async (context) => {
    await addProcessors(context, PROCESSORS);
    await context.resume();
    const times = await timeEach(
      runs,
      PAGE_CLOCK,
      async () => {
        // Nothing is set live: a refusal, which cannot come, is shown as a failure.
        const shown = (failure: Error): void => {
          error.value = String(failure);
        };
        const { node, ready } = createEngineNode(context, loaded, { onFailure: shown, onRefused: shown });
        await ready;
        return node;
      },
      (node) => {
        node.disconnect();
      },
    );
    element("construction-ms", HTMLOutputElement).value = times.map((time) => time.toFixed(3)).join(" ");
  });
});

/**
 * A fresh engine of `patch` (UTF-8 JSON) at `rate` hertz, computed in the precision
 * `computed` and given as binary32, driven by `driven` when it is given: a ramp stamped at
 * frame 0, lasting every frame of `blocks` of its blocks ({@link coveringRamp}), or steps in
 * the middle of each block, stamped by what to call before each quantum ({@link stepper}).
 * How both the timed render and its control set up their engine, so that the control sees
 * what the timing ran.
 */
function prepared(
  module: WebAssembly.Module,
  patch: Uint8Array,
  rate: number,
  computed: Precision,
  blocks: number,
  driven: RampTo | StepsTo | null,
): { engine: WasmEngine<Float32Array>; before: ((quantum: number) => void) | undefined } {
  const engine = WasmEngine.create(module, patch, rate, givenAsBinary32(computed));
  if (driven === null) {
    return { engine, before: undefined };
  }
  if ("values" in driven) {
    return { engine, before: stepper(engine, driven, engine.blockSize) };
  }
  stampRamp(engine, driven, coveringRamp(blocks * engine.blockSize, rate));
  return { engine, before: undefined };
}

/**
 * The precision `asked` names.
 * @throws {Error} when it names none.
 */
function precisionOf(asked: string): Precision {
  const chosen = parsePrecision(asked);
  if (chosen === undefined) {
    throw new Error(`unknown precision: ${asked}`);
  }
  return chosen;
}

/**
 * Times rendering `blocks` blocks of `patch` (JSON text) at `rate` hertz, computed in the
 * precision `asked` and given as binary32 as to Web Audio, in render quanta of 128 frames
 * (`blocks` counted in the module's own engine blocks), on the page's own thread: a fresh
 * engine each time ({@link prepared}, `driven` stamped first so that the box renders by its
 * driven body), one warm-up render first (compiling the code), then `runs` times in
 * milliseconds. What the end-to-end per-box benchmarks call through `page.evaluate`: the
 * same module, compiled by the browser engine, as in its `AudioWorklet`.
 */
async function timeRendering(patch: string, rate: number, asked: string, blocks: number, runs: number, driven: RampTo | StepsTo | null): Promise<number[]> {
  const chosen = precisionOf(asked);
  const module = await WebAssembly.compile(wasm);
  const bytes = new TextEncoder().encode(patch);
  const once = (): number => {
    const { engine, before } = prepared(module, bytes, rate, chosen, blocks, driven);
    return timed(PAGE_CLOCK, () => {
      renderBlocks(engine, blocks, before);
    });
  };
  return timeRuns(runs, once);
}

/**
 * The last quantum heard of the box `driven.box` of `patch` ({@link watchedPatch}) after
 * `blocks` blocks set up as {@link timeRendering} sets them up, its ramp stamped when
 * `ramped`: the control of the end-to-end per-box benchmarks that a driven setting's ramp
 * takes effect.
 */
async function renderWatched(patch: string, rate: number, asked: string, blocks: number, driven: RampTo | StepsTo, ramped: boolean): Promise<number[]> {
  const chosen = precisionOf(asked);
  const module = await WebAssembly.compile(wasm);
  const { engine, before } = prepared(module, new TextEncoder().encode(watchedPatch(patch, driven.box)), rate, chosen, blocks, ramped ? driven : null);
  return Array.from(renderBlocks(engine, blocks, before));
}

Reflect.set(window, "renderWatched", renderWatched);
Reflect.set(window, "timeRendering", timeRendering);
