import { loadPatch } from "@poyetik/audio-wasm/web";
import { afterEach, assert, beforeEach, describe, expect, test, vi } from "vitest";
import { SINE_440 } from "../src/sine.ts";
import { CLOCK_POLL_MS, CLOCK_READS, CLOSE_WAIT_MS, ENGINE_RATES, HISTORY_LIMIT, EnginePlayer, explain, missing, type Environment, type Failure, type Missing, type PlayerState } from "../src/player.ts";
import { CAPABLE, FakeContext, FakeGainNode, READY, WASM, flush, lastContext, log, playerOptions, processor, holdFetch, paramReads, resetFakes, signals, stopPlaying, stubFetch, workletNode } from "./fakes.ts";
import { SAMPLE_RATES } from "./matrix.ts";

/**
 * One render quantum of Web Audio (128 frames, the specification's) at the fakes' 48 kHz, in
 * seconds: how long past a fade's end the player stops the source that marks it.
 */
const QUANTUM = 128 / 48_000;

/** Whether `text` names a lack or a failure the player explains. */
function isProblem(text: string): text is Missing | Failure {
  return ["secure-context", "web-audio", "audio-worklet", "webassembly", "load", "module", "engine", "device"].includes(text);
}

beforeEach(() => {
  resetFakes();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  // The player's state handler throws nothing, whenever the browser calls it.
  expect(FakeContext.reported).toStrictEqual([]);
});

describe("EnginePlayer", () => {
  test("plays the patch, fading in: engine to speakers through the gain, and to the tap", async () => {
    const player = new EnginePlayer(playerOptions());
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    expect(player.latest()).toBeUndefined();
    await player.start();
    expect(log).toStrictEqual([
      "new context",
      "fetch engine.wasm",
      "add module processors.js",
      "connect poyetik-engine -> poyetik-tap",
      "connect poyetik-engine -> gain 0",
      "connect gain 0 -> destination",
      "resume",
      "gain cancel from 1",
      "gain set 0 at 1",
      "gain ramp to 0.25 at 1.02",
    ]);
    expect(workletNode("poyetik-engine")?.options).toMatchObject({ outputChannelCount: [2], processorOptions: { patch: SINE_440, output: { mode: "protected", maximumLookahead: 5, detector: "precise", limiter: { ceiling: -1, lookahead: 1.5, release: 100, adaptivity: 0.5 } } } });
    expect(workletNode("poyetik-tap")?.options).toMatchObject({ channelCount: 1 });
    expect(player.state()).toStrictEqual({ kind: "playing" });
    expect(player.latest()).toStrictEqual({ samples: new Float32Array(), rate: 48_000 });
  });

  test("mutes after the gain stage, which fades as it does unmuted: a stage of gain 0 before the speakers", async () => {
    const player = new EnginePlayer(playerOptions(SINE_440, CAPABLE, { muted: true, gain: 0.5, fade: 0.5 }));
    await player.start();
    expect(log.filter((entry) => entry.startsWith("connect"))).toStrictEqual(["connect poyetik-engine -> poyetik-tap", "connect poyetik-engine -> gain 0", "connect gain 0 -> gain 0", "connect gain 0 -> destination"]);
    const [stage, mute] = FakeGainNode.created;
    // The fade in runs on the gain stage, a quarter then half of the way.
    lastContext()?.advance(0.125);
    expect([stage?.gain.value, mute?.gain.value]).toStrictEqual([0.125, 0]);
    lastContext()?.advance(0.125);
    expect([stage?.gain.value, mute?.gain.value]).toStrictEqual([0.25, 0]);
    // And the fade out from where it is, to silence.
    const stopping = player.stop();
    lastContext()?.advance(0.25);
    expect([stage?.gain.value, mute?.gain.value]).toStrictEqual([0.125, 0]);
    lastContext()?.advance(0.25);
    // Silent at the fade's end, closed a render quantum later.
    expect(stage?.gain.value).toBe(0);
    lastContext()?.advance(QUANTUM);
    await stopping;
    expect([player.state(), stage?.gain.value, FakeGainNode.created.length]).toStrictEqual([{ kind: "stopped" }, 0, 2]);
  });

  test("tells its listeners about every change of state, until they unsubscribe", async () => {
    const player = new EnginePlayer(playerOptions());
    const seen: string[] = [];
    const unsubscribe = player.subscribe(() => seen.push(player.state().kind));
    await player.start();
    await stopPlaying(player);
    unsubscribe();
    await player.start();
    expect(seen).toStrictEqual(["starting", "playing", "stopping", "stopped"]);
    expect(player.state()).toBe(player.state());
  });

  test("keeps the latest samples of the first channel", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const tap = workletNode("poyetik-tap")?.port;
    tap?.deliver([new Float32Array([1, 2, 3]), new Float32Array([9, 9, 9])]);
    tap?.deliver([new Float32Array([4, 5])]);
    expect(player.latest()?.samples).toStrictEqual(new Float32Array([2, 3, 4, 5]));
    tap?.deliver([]);
    expect(player.latest()?.samples).toStrictEqual(new Float32Array([2, 3, 4, 5]));
  });

  test("fails, fading out then closing the context, on a malformed render quantum from the tap", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    lastContext()?.advance(0.5);
    log.length = 0;
    workletNode("poyetik-tap")?.port.deliver("garbage");
    await flush();
    // Failed at once, the tone fading out from its full level on the audio clock.
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "engine", detail: "MessageError: invalid message from the processor: render quantum is not an array" });
    expect(player.latest()).toBeUndefined();
    expect(log).toStrictEqual(["gain cancel from 1.5", "gain set 0.25 at 1.5", "gain ramp to 0 at 1.52", "connect clock offset 0 -> destination", "clock start", `clock stop at ${String(1.52 + QUANTUM)}`]);
    log.length = 0;
    // The context closes only once its clock is past the end of the ramp, a render quantum
    // past it, however early in that quantum a browser tells the source's end.
    lastContext()?.advance(0.01);
    await flush();
    expect(log).toStrictEqual([]);
    lastContext()?.advance(0.01);
    await flush();
    expect(log).toStrictEqual([]);
    lastContext()?.advance(QUANTUM);
    await flush();
    expect(log).toStrictEqual(["post stop", "disconnect poyetik-engine -> poyetik-tap", "close"]);
  });

  test("fails when the engine processor fails while playing, once", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const engine = workletNode("poyetik-engine");
    engine?.port.deliver({ type: "failed", message: "EngineTrap: trapped" });
    engine?.onprocessorerror?.();
    await flush();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "engine", detail: "Error: the engine failed: EngineTrap: trapped" });
    lastContext()?.advance(1);
    await flush();
    expect(log.filter((entry) => entry === "close")).toHaveLength(1);
  });

  test("fails on a refusal of its engine, which it never asks to set anything live", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    workletNode("poyetik-engine")?.port.deliver({ type: "refused", detail: Uint8Array.from(new TextEncoder().encode("no such setting")) });
    await flush();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "engine", detail: "OutputError: the engine refused the output settings, caused by Error: no such setting" });
    lastContext()?.advance(1);
    await flush();
    expect(log.at(-1)).toBe("close");
  });

  test("fails when the engine processor cannot load the patch", async () => {
    // Built in this realm, as the structured clone of a real port would deliver it.
    processor.answer = { type: "rejected", detail: Uint8Array.from(new TextEncoder().encode("bad patch")) };
    const player = new EnginePlayer(playerOptions());
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "engine", detail: "PatchError: the engine rejected the patch, caused by Error: bad patch" });
    expect(log.at(-1)).toBe("close");
  });

  test("knows the arithmetic of the audio thread only once the engine has observed it", async () => {
    const player = new EnginePlayer(playerOptions());
    expect(player.arithmetic()).toBeUndefined();
    await player.start();
    expect(player.arithmetic()).toStrictEqual({ binary32: { operands: true, results: true }, binary64: { operands: true, results: true } });
    await stopPlaying(player);
    const flushed = { binary32: { operands: false, results: true }, binary64: { operands: true, results: false } };
    processor.answer = { type: "ready", subnormals: flushed };
    await player.start();
    expect(player.arithmetic()).toStrictEqual(flushed);
  });

  test("tells what the output stage replaced while playing, forgets it at the next start, and ignores a closed session's", async () => {
    const player = new EnginePlayer(playerOptions());
    expect(player.replaced()).toBeUndefined();
    await player.start();
    const changes: string[] = [];
    player.subscribe(() => changes.push(player.state().kind));
    const first = { count: 2, first: { frame: 9, channel: 1 } };
    workletNode("poyetik-engine")?.port.deliver({ type: "replaced", replaced: first });
    expect(player.replaced()).toStrictEqual(first);
    expect(changes).toStrictEqual(["playing"]);
    const more = { count: 40, first: { frame: 9, channel: 1 } };
    workletNode("poyetik-engine")?.port.deliver({ type: "replaced", replaced: more });
    expect(player.replaced()).toStrictEqual(more);
    const engine = workletNode("poyetik-engine");
    await stopPlaying(player);
    expect(player.replaced()).toStrictEqual(more);
    // A report of the session just stopped changes nothing.
    engine?.port.deliver({ type: "replaced", replaced: { count: 41, first: { frame: 9, channel: 1 } } });
    expect(player.replaced()).toStrictEqual(more);
    // Forgotten before the next start is told: its first notification carries no report.
    const told: string[] = [];
    player.subscribe(() => told.push(`${player.state().kind} ${String(player.replaced()?.count)}`));
    await player.start();
    expect(told).toStrictEqual(["starting undefined", "playing undefined"]);
    expect(player.replaced()).toBeUndefined();
  });

  test("forgets what the output stage replaced when a start fails at once, before telling the failure", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    workletNode("poyetik-engine")?.port.deliver({ type: "replaced", replaced: { count: 2, first: { frame: 9, channel: 1 } } });
    await stopPlaying(player);
    FakeContext.refuses.add("create");
    const told: string[] = [];
    player.subscribe(() => told.push(`${player.state().kind} ${String(player.replaced()?.count)}`));
    await player.start();
    expect(told).toStrictEqual(["failed undefined"]);
  });

  test("starts once, even when asked twice at once", async () => {
    const player = new EnginePlayer(playerOptions());
    const first = player.start();
    const second = player.start();
    expect(second).toBe(first);
    await Promise.all([first, second]);
    await player.start();
    expect(FakeContext.created).toHaveLength(1);
  });

  test("cancels a start at once: closes its context, and settles the start", async () => {
    const player = new EnginePlayer(playerOptions());
    const starting = player.start();
    const stopping = player.stop();
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    await Promise.all([starting, stopping]);
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    expect(lastContext()?.state).toBe("closed");
    expect(signals.map((signal) => signal.aborted)).toStrictEqual([true]);
  });

  test("cancels a download that never answers, then downloads anew and plays", async () => {
    stubFetch("never");
    const player = new EnginePlayer(playerOptions());
    const starting = player.start();
    await flush();
    expect(player.state()).toStrictEqual({ kind: "starting" });
    await player.stop();
    await starting;
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    expect(signals.map((signal) => signal.aborted)).toStrictEqual([true]);
    stubFetch();
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "playing" });
    expect(log.filter((entry) => entry.startsWith("fetch"))).toStrictEqual(["fetch engine.wasm", "fetch engine.wasm"]);
    expect(FakeContext.created.map((context) => context.state)).toStrictEqual(["closed", "running"]);
  });

  test("cancels a start whose engine never answers", async () => {
    processor.answer = undefined;
    const player = new EnginePlayer(playerOptions());
    const starting = player.start();
    await vi.waitFor(() => {
      expect(workletNode("poyetik-engine")).toBeDefined();
    });
    await player.stop();
    await starting;
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    expect(log.slice(-3)).toStrictEqual(["post stop", "disconnect poyetik-engine -> poyetik-tap", "close"]);
  });

  test("cancelled right after its last wait, never plays", async () => {
    let answer = (): void => undefined;
    FakeContext.resuming = new Promise((resolve) => {
      answer = () => {
        resolve(undefined);
      };
    });
    const player = new EnginePlayer(playerOptions());
    const starting = player.start();
    await vi.waitFor(() => {
      expect(log).toContain("resume");
    });
    // The resume answers, and a cancel comes before the start sees the answer.
    answer();
    queueMicrotask(() => {
      void player.stop();
    });
    await starting;
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    expect(lastContext()?.state).toBe("closed");
  });

  test("stops by fading out on the audio clock, then closing; once", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    log.length = 0;
    const first = player.stop();
    expect(player.stop()).toBe(first);
    expect(player.state()).toStrictEqual({ kind: "stopping" });
    // The context closes only once its clock is past the end of the ramp: not within the
    // render quantum that holds it (from 1.018666…, where a browser may tell a source stopped
    // at the ramp's end ended), nor at its end, but a quantum past it.
    lastContext()?.advance(0.01);
    await flush();
    expect(player.state()).toStrictEqual({ kind: "stopping" });
    lastContext()?.advance(0.009);
    await flush();
    expect(player.state()).toStrictEqual({ kind: "stopping" });
    lastContext()?.advance(0.001);
    await flush();
    expect(player.state()).toStrictEqual({ kind: "stopping" });
    lastContext()?.advance(QUANTUM);
    await first;
    // Stopped as the fade in starts: from silence, its level then.
    expect(log).toStrictEqual([
      "gain cancel from 1",
      "gain set 0 at 1",
      "gain ramp to 0 at 1.02",
      "connect clock offset 0 -> destination",
      "clock start",
      `clock stop at ${String(1.02 + QUANTUM)}`,
      "post stop",
      "disconnect poyetik-engine -> poyetik-tap",
      "close",
    ]);
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    expect(player.latest()).toBeUndefined();
    log.length = 0;
    await player.stop();
    expect(log).toStrictEqual([]);
  });

  test.each(["suspended", "interrupted"] as const)("stops at once when the browser makes the context %s during the fade out", async (state) => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const stopping = player.stop();
    lastContext()?.become(state);
    await stopping;
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    expect(lastContext()?.state).toBe("closed");
  });

  test("fails during the fade out, which goes on to its end, never ramped anew; settles the stop, then starts and stops a new session", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    log.length = 0;
    const stopping = player.stop();
    workletNode("poyetik-engine")?.onprocessorerror?.();
    await flush();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "engine", detail: "Error: the engine processor failed" });
    expect(lastContext()?.state).toBe("running");
    lastContext()?.advance(1);
    await stopping;
    await flush();
    expect(log.filter((entry) => entry.startsWith("gain ") || entry === "close")).toStrictEqual(["gain cancel from 1", "gain set 0 at 1", "gain ramp to 0 at 1.02", "close"]);
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "engine", detail: "Error: the engine processor failed" });
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "playing" });
    const again = player.stop();
    expect(again).not.toBe(stopping);
    lastContext()?.advance(1);
    await again;
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    expect(FakeContext.created.map((context) => context.state)).toStrictEqual(["closed", "closed"]);
  });

  test.each(["stop", "failure"] as const)("goes on fading out through a %s when the browser reports the context running again during the fade", async (by) => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    if (by === "stop") {
      void player.stop();
    } else {
      workletNode("poyetik-engine")?.onprocessorerror?.();
    }
    await flush();
    lastContext()?.become("running");
    await flush();
    expect([lastContext()?.state, log.at(-1)]).toStrictEqual(["running", `clock stop at ${String(1.02 + QUANTUM)}`]);
    lastContext()?.advance(1);
    await flush();
    expect(lastContext()?.state).toBe("closed");
  });

  test("fails, without closing twice, when the browser closes the context during the fade out", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    log.length = 0;
    const stopping = player.stop();
    lastContext()?.become("closed");
    await stopping;
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "device", detail: "Error: the browser closed the audio device" });
    expect(log.filter((entry) => entry === "close")).toStrictEqual([]);
  });

  test("follows the browser: suspended, resumed, closed", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const context = lastContext();
    context?.become("suspended");
    expect(player.state()).toStrictEqual({ kind: "suspended", refused: false });
    expect(player.latest()).toBeUndefined();
    context?.become("suspended");
    expect(player.state()).toStrictEqual({ kind: "suspended", refused: false });
    await player.resume();
    expect(player.state()).toStrictEqual({ kind: "playing" });
    context?.become("running");
    expect(player.state()).toStrictEqual({ kind: "playing" });
    log.length = 0;
    context?.become("closed");
    await flush();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "device", detail: "Error: the browser closed the audio device" });
    expect(log).toStrictEqual(["post stop", "disconnect poyetik-engine -> poyetik-tap"]);
  });

  test("fails on the device when the browser closes the context during the download", async () => {
    const answer = holdFetch();
    const player = new EnginePlayer(playerOptions());
    const starting = player.start();
    await vi.waitFor(() => {
      expect(log).toContain("fetch engine.wasm");
    });
    lastContext()?.become("closed");
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "device", detail: "Error: the browser closed the audio device" });
    answer();
    await starting;
    await flush();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "device", detail: "Error: the browser closed the audio device" });
  });

  test("fails on the device when the browser closes the context while the engine gets ready", async () => {
    processor.answer = undefined;
    const player = new EnginePlayer(playerOptions());
    const starting = player.start();
    await vi.waitFor(() => {
      expect(workletNode("poyetik-engine")).toBeDefined();
    });
    lastContext()?.become("closed");
    await starting;
    await flush();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "device", detail: "Error: the browser closed the audio device" });
  });

  test("ignores the browser while starting: the start decides", async () => {
    processor.answer = undefined;
    const player = new EnginePlayer(playerOptions());
    const starting = player.start();
    await vi.waitFor(() => {
      expect(workletNode("poyetik-engine")).toBeDefined();
    });
    lastContext()?.become("running");
    lastContext()?.become("suspended");
    expect(player.state()).toStrictEqual({ kind: "starting" });
    workletNode("poyetik-engine")?.port.deliver(READY);
    await starting;
    expect(player.state()).toStrictEqual({ kind: "playing" });
  });

  test("ignores the context of an earlier session", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const old = lastContext();
    await stopPlaying(player);
    await player.start();
    const seen: string[] = [];
    player.subscribe(() => seen.push(player.state().kind));
    old?.become("suspended");
    old?.become("running");
    expect(player.state()).toStrictEqual({ kind: "playing" });
    expect(seen).toStrictEqual([]);
  });

  test("stops again after starting again", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    await stopPlaying(player);
    await player.start();
    await stopPlaying(player);
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    expect(FakeContext.created.map((context) => context.state)).toStrictEqual(["closed", "closed"]);
  });

  test("stays suspended when the browser refuses to resume, says so, and closes at once when stopped", async () => {
    FakeContext.resumesTo = "suspended";
    const player = new EnginePlayer(playerOptions());
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "suspended", refused: false });
    await player.resume();
    expect(player.state()).toStrictEqual({ kind: "suspended", refused: true });
    expect(player.state()).toBe(player.state());
    log.length = 0;
    await player.stop();
    expect(log).toStrictEqual(["post stop", "disconnect poyetik-engine -> poyetik-tap", "close"]);
    expect(player.state()).toStrictEqual({ kind: "stopped" });
  });

  test("forgets a refused resume once the browser resumes", async () => {
    FakeContext.resumesTo = "suspended";
    const player = new EnginePlayer(playerOptions());
    await player.start();
    await player.resume();
    lastContext()?.become("running");
    expect(player.state()).toStrictEqual({ kind: "playing" });
    lastContext()?.become("suspended");
    expect(player.state()).toStrictEqual({ kind: "suspended", refused: false });
  });

  test.each(["user", "browser"] as const)("fades in again after a suspension, resumed by the %s", async (by) => {
    // Neither the default gain nor the default fade: values the code cannot hard-code.
    const player = new EnginePlayer(playerOptions(SINE_440, CAPABLE, { gain: 0.5, fade: 0.005 }));
    await player.start();
    const context = lastContext();
    context?.advance(0.5);
    log.length = 0;
    // The ramp waits on the frozen clock: it plays from where the sound stopped, at the resume.
    context?.become("suspended");
    expect(log).toStrictEqual(["gain cancel from 1.5", "gain set 0 at 1.5", "gain ramp to 0.5 at 1.505"]);
    log.length = 0;
    if (by === "user") {
      await player.resume();
    } else {
      context?.become("running");
    }
    expect(player.state()).toStrictEqual({ kind: "playing" });
    expect(log.filter((entry) => entry.startsWith("gain"))).toStrictEqual([]);
  });

  test("arms no fade in on a clock the browser reports non-finite, which an AudioParam refuses: silent at once, it fades in when the context runs again", async () => {
    const player = new EnginePlayer(playerOptions(SINE_440, CAPABLE, { gain: 0.5, fade: 0.005 }));
    await player.start();
    const context = lastContext();
    log.length = 0;
    for (const clock of [Number.NaN, Number.POSITIVE_INFINITY]) {
      if (context !== undefined) {
        context.currentTime = clock;
      }
      context?.become("suspended");
      expect(FakeContext.reported).toStrictEqual([]);
      expect(player.state()).toStrictEqual({ kind: "suspended", refused: false });
      expect(log).toStrictEqual(["gain cancel from 0", "gain value 0"]);
      log.length = 0;
      if (context !== undefined) {
        context.currentTime = 3;
      }
      context?.become("running");
      expect(player.state()).toStrictEqual({ kind: "playing" });
      expect(log).toStrictEqual(["gain cancel from 3", "gain set 0 at 3", "gain ramp to 0.5 at 3.005"]);
      log.length = 0;
      // Once faded in, a run of the context fades in no more.
      context?.become("suspended");
      context?.become("running");
      expect(log).toStrictEqual(["gain cancel from 3", "gain set 0 at 3", "gain ramp to 0.5 at 3.005"]);
      log.length = 0;
    }
    expect(FakeContext.reported).toStrictEqual([]);
  });

  /** Starts `player` on a context whose clock the browser reports as `clock` once resumed: until the test makes it a time. */
  async function startOnClock(player: EnginePlayer, clock: number): Promise<{ starting: Promise<void>; context: FakeContext | undefined }> {
    let answer = (): void => undefined;
    FakeContext.resuming = new Promise((resolve) => {
      answer = () => {
        resolve(undefined);
      };
    });
    const starting = player.start();
    await vi.waitFor(() => {
      expect(log).toContain("resume");
    });
    const context = lastContext();
    if (context !== undefined) {
      context.currentTime = clock;
    }
    log.length = 0;
    answer();
    await flush();
    return { starting, context };
  }

  test("waits 1 s at most for the browser to close a context", () => {
    expect(CLOSE_WAIT_MS).toBe(1000);
  });

  /** Whether `promise` has settled, after the callbacks already due have run. */
  async function settled(promise: Promise<void>): Promise<boolean> {
    let done = false;
    // Settled either way: a rejection counts as settled, never as an unhandled rejection the runner reports.
    void promise.then(
      () => {
        done = true;
      },
      () => {
        done = true;
      },
    );
    await vi.advanceTimersByTimeAsync(0);
    return done;
  }

  test.each(["cancel", "stop"] as const)("settles a %s after 1 s when the browser never closes the context, stopped at once, and starts again", async (by) => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    FakeContext.closesNever = true;
    const player = new EnginePlayer(playerOptions());
    const starting = player.start();
    if (by === "stop") {
      await starting;
    }
    const stopping = player.stop();
    lastContext()?.advance(1);
    await vi.advanceTimersByTimeAsync(0);
    expect([player.state(), log.at(-1), lastContext()?.state]).toStrictEqual([{ kind: "stopped" }, "close, never settled", by === "stop" ? "running" : "suspended"]);
    // The start settles at once, a cancelled one too: it never waits for the close.
    expect(await settled(starting)).toBe(true);
    await vi.advanceTimersByTimeAsync(999);
    expect(await settled(stopping)).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    expect(await settled(stopping)).toBe(true);
    // A new start opens a new context, and plays.
    FakeContext.closesNever = false;
    await player.start();
    expect([player.state(), FakeContext.created.length]).toStrictEqual([{ kind: "playing" }, 2]);
  });

  test("fails at once when the browser never closes the context, its close's timer gone after 1 s", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    FakeContext.closesNever = true;
    const player = new EnginePlayer(playerOptions());
    await player.start();
    workletNode("poyetik-engine")?.onprocessorerror?.();
    lastContext()?.advance(1);
    await vi.advanceTimersByTimeAsync(0);
    expect([player.state(), log.at(-1), vi.getTimerCount()]).toStrictEqual([{ kind: "failed", cause: "engine", detail: "Error: the engine processor failed" }, "close, never settled", 1]);
    await vi.advanceTimersByTimeAsync(1000);
    expect(vi.getTimerCount()).toBe(0);
  });

  test("leaves no timer once the browser closed the context", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const stopping = player.stop();
    lastContext()?.advance(1);
    await vi.advanceTimersByTimeAsync(0);
    expect([await settled(stopping), lastContext()?.state, vi.getTimerCount()]).toStrictEqual([true, "closed", 0]);
  });

  test.each(["stop", "failure"] as const)("ends a %s's fade out of 20 ms after 1036 ms when the context runs but its clock never advances, closes it once, and starts again", async (by) => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const player = new EnginePlayer(playerOptions(SINE_440, CAPABLE, { fade: 0.02 }));
    await player.start();
    const context = lastContext();
    log.length = 0;
    // The clock never advances: neither the ramp's end nor a change of state comes. The bound,
    // derived apart: the fade's 20 ms, a render quantum at the lowest rate (128 frames at
    // 8 kHz, 16 ms), and the 1000 ms the player grants the browser to act.
    let ending = Promise.resolve();
    if (by === "stop") {
      ending = player.stop();
    } else {
      // A failure fades out unawaited: its end shows in the context's close.
      workletNode("poyetik-engine")?.onprocessorerror?.();
    }
    await vi.advanceTimersByTimeAsync(1035);
    expect([log.filter((entry) => entry === "close"), context?.state]).toStrictEqual([[], "running"]);
    await vi.advanceTimersByTimeAsync(1);
    await ending;
    expect([log.filter((entry) => entry === "close"), context?.state, player.state().kind]).toStrictEqual([["close"], "closed", by === "stop" ? "stopped" : "failed"]);
    await player.start();
    expect([player.state(), FakeContext.created.length]).toStrictEqual([{ kind: "playing" }, 2]);
  });

  test("bounds a fade out's wait at the longest a timer waits, 2^31 - 1 ms, whatever the fade", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const player = new EnginePlayer(playerOptions(SINE_440, CAPABLE, { fade: 1e9 }));
    await player.start();
    const stopping = player.stop();
    // A longer delay would overflow a browser's timer, which would then fire at once.
    await vi.advanceTimersByTimeAsync(2 ** 31 - 2);
    expect(lastContext()?.state).toBe("running");
    await vi.advanceTimersByTimeAsync(1);
    await stopping;
    expect(lastContext()?.state).toBe("closed");
  });

  test("stops listening to the context's state once a fade out ended", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const context = lastContext();
    const listened: (AbortSignal | undefined)[] = [];
    const add = context?.addEventListener.bind(context);
    if (context === undefined || add === undefined) {
      throw new Error("no context");
    }
    context.addEventListener = (type: string, listener: EventListenerOrEventListenerObject | null, options?: AddEventListenerOptions | boolean) => {
      listened.push(typeof options === "object" ? options.signal : undefined);
      add(type, listener, options);
    };
    await stopPlaying(player);
    expect(listened.map((signal) => signal?.aborted)).toStrictEqual([true]);
  });

  test("reads the audio clock 50 times at most, 20 ms apart while the timers run on time", () => {
    expect([CLOCK_POLL_MS, CLOCK_READS]).toStrictEqual([20, 50]);
  });

  test.each([Number.NaN, Number.POSITIVE_INFINITY])("starts on a running context whose clock is no time (%s) by waiting for it, never playing silent, then fades in", async (clock) => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const player = new EnginePlayer(playerOptions(SINE_440, CAPABLE, { gain: 0.5, fade: 0.005 }));
    const { starting, context } = await startOnClock(player, clock);
    // Silent at once, untimed, and still starting: the page does not say it plays.
    expect(player.state()).toStrictEqual({ kind: "starting" });
    expect(log).toStrictEqual(["gain cancel from 0", "gain value 0"]);
    log.length = 0;
    await vi.advanceTimersByTimeAsync(20 * 3);
    expect(player.state()).toStrictEqual({ kind: "starting" });
    expect(log).toStrictEqual([]);
    if (context !== undefined) {
      context.currentTime = 2;
    }
    await vi.advanceTimersByTimeAsync(20);
    await starting;
    expect(log).toStrictEqual(["gain cancel from 2", "gain set 0 at 2", "gain ramp to 0.5 at 2.005"]);
    expect(player.state()).toStrictEqual({ kind: "playing" });
    expect(vi.getTimerCount()).toBe(0);
  });

  test("fails on the device when the running context's clock stays no time for 50 reads 20 ms apart", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const player = new EnginePlayer(playerOptions());
    const { starting } = await startOnClock(player, Number.NaN);
    await vi.advanceTimersByTimeAsync(1000 - 20);
    expect(player.state()).toStrictEqual({ kind: "starting" });
    await vi.advanceTimersByTimeAsync(20);
    await starting;
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "device", detail: "Error: the browser's audio clock is not a time" });
    expect(lastContext()?.state).toBe("closed");
    expect(log.filter((entry) => entry.startsWith("gain "))).toStrictEqual(["gain cancel from 0", "gain value 0"]);
  });

  test("cancels a start waiting for the audio clock: stops at once, and never fades in", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const player = new EnginePlayer(playerOptions());
    const { starting, context } = await startOnClock(player, Number.NaN);
    await player.stop();
    await starting;
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    if (context !== undefined) {
      context.currentTime = 2;
    }
    await vi.advanceTimersByTimeAsync(1000);
    expect(log.filter((entry) => entry.startsWith("gain "))).toStrictEqual(["gain cancel from 0", "gain value 0"]);
    expect(player.state()).toStrictEqual({ kind: "stopped" });
  });

  test("starts suspended on a suspended context whose clock is no time, waiting for nothing: it fades in when the context runs", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    FakeContext.resumesTo = "suspended";
    const player = new EnginePlayer(playerOptions());
    const { starting, context } = await startOnClock(player, Number.NaN);
    await starting;
    expect(player.state()).toStrictEqual({ kind: "suspended", refused: false });
    expect(vi.getTimerCount()).toBe(0);
    if (context !== undefined) {
      context.currentTime = 2;
    }
    context?.become("running");
    expect(player.state()).toStrictEqual({ kind: "playing" });
    expect(log.filter((entry) => entry.startsWith("gain "))).toStrictEqual(["gain cancel from 0", "gain value 0", "gain cancel from 2", "gain set 0 at 2", "gain ramp to 0.25 at 2.02"]);
  });

  test.each(["user", "browser"] as const)("says it resumes while a context resumed by the %s runs on a clock that is no time, then plays once it fades in", async (by) => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const context = lastContext();
    if (context !== undefined) {
      context.currentTime = Number.NaN;
    }
    context?.become("suspended");
    log.length = 0;
    if (by === "user") {
      await player.resume();
    } else {
      context?.become("running");
    }
    // Waiting for the clock is no refusal of the browser, and no sound.
    expect(player.state()).toStrictEqual({ kind: "resuming" });
    // A second run of the context reported meanwhile waits on the same reads.
    context?.become("running");
    expect(vi.getTimerCount()).toBe(1);
    await vi.advanceTimersByTimeAsync(20);
    expect(player.state()).toStrictEqual({ kind: "resuming" });
    if (context !== undefined) {
      context.currentTime = 4;
    }
    await vi.advanceTimersByTimeAsync(20);
    expect(player.state()).toStrictEqual({ kind: "playing" });
    expect(log.filter((entry) => entry.startsWith("gain "))).toStrictEqual(["gain cancel from 4", "gain set 0 at 4", "gain ramp to 0.25 at 4.02"]);
    expect(vi.getTimerCount()).toBe(0);
  });

  test("leaves a refused resume's state at the next Resume, resuming, once, while the browser runs the context waiting for its clock", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const context = lastContext();
    if (context !== undefined) {
      context.currentTime = Number.NaN;
    }
    context?.become("suspended");
    FakeContext.resumesTo = "suspended";
    await player.resume();
    expect(player.state()).toStrictEqual({ kind: "suspended", refused: true });
    const seen: unknown[] = [];
    player.subscribe(() => seen.push(player.state()));
    FakeContext.resumesTo = "running";
    await player.resume();
    // The browser no longer refuses: the page says it resumes, once, while the tone waits silent.
    expect(player.state()).toStrictEqual({ kind: "resuming" });
    expect(seen).toStrictEqual([{ kind: "resuming" }]);
    if (context !== undefined) {
      context.currentTime = 3;
    }
    await vi.advanceTimersByTimeAsync(20);
    expect(player.state()).toStrictEqual({ kind: "playing" });
  });

  test("stops when asked while a resume the browser refuses is answered, never said refused", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    lastContext()?.become("suspended");
    FakeContext.resumesTo = "suspended";
    const seen: unknown[] = [];
    player.subscribe(() => seen.push(player.state()));
    // Stop is pressed before the browser's answer reaches the player.
    const resuming = player.resume();
    const stopping = player.stop();
    await Promise.all([resuming, stopping]);
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    expect(seen).toStrictEqual([{ kind: "resuming" }, { kind: "stopping" }, { kind: "stopped" }]);
  });

  test("says each refused resume anew, a state of its own, resuming between them", async () => {
    FakeContext.resumesTo = "suspended";
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const seen: PlayerState[] = [];
    player.subscribe(() => seen.push(player.state()));
    await player.resume();
    const first = player.state();
    await player.resume();
    expect(seen).toStrictEqual([{ kind: "resuming" }, { kind: "suspended", refused: true }, { kind: "resuming" }, { kind: "suspended", refused: true }]);
    // Two objects: a page keeping the state it renders sees the second refusal as a change.
    expect(seen[1]).toBe(first);
    expect(seen[3] === first).toBe(false);
  });

  test("resumes while the browser has not answered: Stop stops it, the answer then changing nothing, on a context that could not be closed too", async () => {
    FakeContext.resumesTo = "suspended";
    const player = new EnginePlayer(playerOptions());
    await player.start();
    FakeContext.refuses.add("close");
    let answer = (): void => undefined;
    FakeContext.resuming = new Promise((resolve) => {
      answer = () => {
        resolve(undefined);
      };
    });
    const resuming = player.resume();
    expect(player.state()).toStrictEqual({ kind: "resuming" });
    await player.stop();
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    answer();
    await resuming;
    expect([player.state(), lastContext()?.state]).toStrictEqual([{ kind: "stopped" }, "suspended"]);
  });

  test.each(["suspended", "interrupted"] as const)("says a resume refused when the browser makes the context %s before it answers", async (state) => {
    FakeContext.resumesTo = "suspended";
    const player = new EnginePlayer(playerOptions());
    await player.start();
    let answer = (): void => undefined;
    FakeContext.resuming = new Promise((resolve) => {
      answer = () => {
        resolve(undefined);
      };
    });
    const resuming = player.resume();
    lastContext()?.become(state);
    expect(player.state()).toStrictEqual({ kind: "suspended", refused: false });
    answer();
    await resuming;
    expect(player.state()).toStrictEqual({ kind: "suspended", refused: true });
  });

  test("says a resume refused while the context waits for its clock is refused, before the next read", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const context = lastContext();
    if (context !== undefined) {
      context.currentTime = Number.NaN;
    }
    context?.become("suspended");
    context?.become("running");
    // The browser suspends the context while its clock is waited for: the read is still due.
    context?.become("suspended");
    expect(vi.getTimerCount()).toBe(1);
    const seen: unknown[] = [];
    player.subscribe(() => seen.push(player.state()));
    FakeContext.resumesTo = "suspended";
    await player.resume();
    expect(player.state()).toStrictEqual({ kind: "suspended", refused: true });
    expect(seen).toStrictEqual([{ kind: "resuming" }, { kind: "suspended", refused: true }]);
    // The read comes due and changes nothing: the context still does not run.
    await vi.advanceTimersByTimeAsync(20);
    expect(player.state()).toStrictEqual({ kind: "suspended", refused: true });
    expect(vi.getTimerCount()).toBe(0);
  });

  test("fails on the device when a resumed context's clock stays no time for 50 reads 20 ms apart", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const context = lastContext();
    if (context !== undefined) {
      context.currentTime = Number.NaN;
    }
    context?.become("suspended");
    context?.become("running");
    await vi.advanceTimersByTimeAsync(1000 - 20);
    expect(player.state()).toStrictEqual({ kind: "resuming" });
    await vi.advanceTimersByTimeAsync(20);
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "device", detail: "Error: the browser's audio clock is not a time" });
  });

  test("goes on counting the reads of a wait the context leaves and takes up again within one read's pause", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const context = lastContext();
    if (context !== undefined) {
      context.currentTime = Number.NaN;
    }
    context?.become("suspended");
    context?.become("running");
    await vi.advanceTimersByTimeAsync(20 * 30);
    // Suspended and run again before the next read: the same wait, and the same count.
    context?.become("suspended");
    context?.become("running");
    expect(vi.getTimerCount()).toBe(1);
    await vi.advanceTimersByTimeAsync(20 * 20 - 20);
    expect(player.state()).toStrictEqual({ kind: "resuming" });
    await vi.advanceTimersByTimeAsync(20);
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "device", detail: "Error: the browser's audio clock is not a time" });
  });

  test("is paused again when the context waiting for its clock is suspended again, and waits anew at its next run", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const context = lastContext();
    if (context !== undefined) {
      context.currentTime = Number.NaN;
    }
    context?.become("suspended");
    context?.become("running");
    await vi.advanceTimersByTimeAsync(20 * 10);
    context?.become("suspended");
    await vi.advanceTimersByTimeAsync(20);
    expect(vi.getTimerCount()).toBe(0);
    expect(player.state()).toStrictEqual({ kind: "suspended", refused: false });
    // 50 reads again from the next run.
    context?.become("running");
    await vi.advanceTimersByTimeAsync(1000 - 20);
    expect(player.state()).toStrictEqual({ kind: "resuming" });
    if (context !== undefined) {
      context.currentTime = 5;
    }
    await vi.advanceTimersByTimeAsync(20);
    expect(player.state()).toStrictEqual({ kind: "playing" });
  });

  test("stops a context waiting for its clock at once, silent, and never fades it in", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const context = lastContext();
    if (context !== undefined) {
      context.currentTime = Number.NaN;
    }
    context?.become("suspended");
    context?.become("running");
    log.length = 0;
    await player.stop();
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    if (context !== undefined) {
      context.currentTime = 2;
    }
    await vi.advanceTimersByTimeAsync(1000);
    // Silent since the fade in was due: nothing more scheduled, before or after the stop.
    expect(log.filter((entry) => entry.startsWith("gain "))).toStrictEqual([]);
    expect(log.at(-1)).toBe("close");
  });

  test("stops a context whose clock became a time while it waited for it, fading out, never playing", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const context = lastContext();
    if (context !== undefined) {
      context.currentTime = Number.NaN;
    }
    context?.become("suspended");
    context?.become("running");
    if (context !== undefined) {
      context.currentTime = 2;
    }
    log.length = 0;
    const stopping = player.stop();
    // The next read finds the fade out scheduled: no fade in is due any more.
    await vi.advanceTimersByTimeAsync(20);
    expect(player.state()).toStrictEqual({ kind: "stopping" });
    context?.advance(1);
    await stopping;
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    expect(log.filter((entry) => entry.startsWith("gain "))).toStrictEqual(["gain cancel from 2", "gain set 0 at 2", "gain ramp to 0 at 2.02"]);
  });

  test.each([Number.NaN, Number.NEGATIVE_INFINITY])("stops a playing context whose clock is no time (%s): silent at once, untimed, stopped, never a failure", async (clock) => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const context = lastContext();
    if (context !== undefined) {
      context.currentTime = clock;
    }
    log.length = 0;
    await player.stop();
    expect(player.state()).toStrictEqual({ kind: "stopped" });
    expect(log).toStrictEqual(["gain cancel from 0", "gain value 0", "post stop", "disconnect poyetik-engine -> poyetik-tap", "close"]);
  });

  test("fades in once at the start, a run of the context reported while it starts arming nothing more", async () => {
    let answer = (): void => undefined;
    FakeContext.resuming = new Promise((resolve) => {
      answer = () => {
        resolve(undefined);
      };
    });
    const player = new EnginePlayer(playerOptions(SINE_440, CAPABLE, { gain: 0.5, fade: 0.005 }));
    const starting = player.start();
    await vi.waitFor(() => {
      expect(log).toContain("resume");
    });
    // The browser runs the context, and says so, before the resume answers.
    lastContext()?.become("running");
    expect(log.filter((entry) => entry.startsWith("gain"))).toStrictEqual([]);
    answer();
    await starting;
    expect(player.state()).toStrictEqual({ kind: "playing" });
    expect(log.filter((entry) => entry.startsWith("gain "))).toStrictEqual(["gain cancel from 1", "gain set 0 at 1", "gain ramp to 0.5 at 1.005"]);
  });

  test("schedules no fade in when suspended while stopping", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const stopping = player.stop();
    log.length = 0;
    lastContext()?.become("suspended");
    await stopping;
    expect(log.filter((entry) => entry.startsWith("gain"))).toStrictEqual([]);
  });

  test("resumes only when suspended", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.resume();
    await player.start();
    log.length = 0;
    await player.resume();
    expect(log).toStrictEqual([]);
  });

  test("ignores what a closed session reports", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const context = lastContext();
    const engine = workletNode("poyetik-engine");
    await stopPlaying(player);
    context?.become("closed");
    engine?.port.deliver({ type: "failed", message: "late" });
    await flush();
    expect(player.state()).toStrictEqual({ kind: "stopped" });
  });

  test("fetches the engine once, and starts again in a new context", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    await stopPlaying(player);
    log.length = 0;
    await player.start();
    expect(log.filter((entry) => entry.startsWith("fetch"))).toStrictEqual([]);
    expect(FakeContext.created).toHaveLength(2);
  });

  test("fails, closing the context, when the engine cannot be fetched; and can start again", async () => {
    stubFetch(404);
    const player = new EnginePlayer(playerOptions());
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "load", detail: "Error: cannot load the engine from engine.wasm (HTTP 404)" });
    expect(log).toStrictEqual(["new context", "fetch engine.wasm", "close"]);
    expect(player.latest()).toBeUndefined();
    stubFetch();
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "playing" });
  });

  test("acknowledges a failure when stopped", async () => {
    stubFetch(404);
    const player = new EnginePlayer(playerOptions());
    await player.start();
    await player.stop();
    expect(player.state()).toStrictEqual({ kind: "stopped" });
  });

  test("fails when the patch is rejected", async () => {
    const player = new EnginePlayer(playerOptions(new TextEncoder().encode("{}")));
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "engine", detail: "PatchError: the engine rejected the patch, caused by Error: invalid patch: missing field `format` at line 1 column 2" });
    expect(log.at(-1)).toBe("close");
  });

  test("does not leave the start state when a failure came first", async () => {
    // The engine answers nothing: the tap fails before the start completes.
    processor.answer = undefined;
    const player = new EnginePlayer(playerOptions());
    const starting = player.start();
    await vi.waitFor(() => {
      expect(workletNode("poyetik-tap")).toBeDefined();
    });
    workletNode("poyetik-tap")?.port.deliver("garbage");
    workletNode("poyetik-engine")?.port.deliver(READY);
    await starting;
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "engine", detail: "MessageError: invalid message from the processor: render quantum is not an array" });
  });

  test("never throws nor rejects when no context can be created: fails instead", async () => {
    FakeContext.refuses.add("create");
    const player = new EnginePlayer(playerOptions());
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "device", detail: "NotSupportedError: no device" });
    expect(log).toStrictEqual([]);
  });

  test("never rejects when the browser refuses to resume: fails, closing the context once", async () => {
    FakeContext.resumesTo = "suspended";
    const player = new EnginePlayer(playerOptions());
    await player.start();
    FakeContext.refuses.add("resume");
    log.length = 0;
    await player.resume();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "device", detail: "InvalidStateError: closing" });
    expect(log).toStrictEqual(["post stop", "disconnect poyetik-engine -> poyetik-tap", "close"]);
  });

  test("never rejects when the context cannot be closed", async () => {
    FakeContext.refuses.add("close");
    stubFetch(404);
    const player = new EnginePlayer(playerOptions());
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "load", detail: "Error: cannot load the engine from engine.wasm (HTTP 404)" });
    stubFetch();
    await player.start();
    await stopPlaying(player);
    expect(player.state()).toStrictEqual({ kind: "stopped" });
  });

  // The gain's value on the main thread lags the audio thread, and WebKit read it as no number
  // right after a ramp was scheduled (W-1, a "non-finite" error it gave twice): never read.
  test.each([
    // Into the fade in, a fade of 0.5 s to 0.5: times and levels exact in binary.
    [0.5, 0, 0],
    [0.5, 0.125, 0.125],
    [0.5, 0.25, 0.25],
    [0.5, 0.375, 0.375],
    [0.5, 0.5, 0.5],
    [0.5, 2, 0.5],
    // A fade of no length is at its level at once, at its start.
    [0, 0, 0.5],
  ])("fades out with a fade of %s s from the level it scheduled %s s into the fade in, %s, never the gain's value", async (fade, into, level) => {
    for (const read of [Number.NaN, 0.875]) {
      resetFakes();
      paramReads.value = read;
      const player = new EnginePlayer(playerOptions(SINE_440, CAPABLE, { gain: 0.5, fade }));
      await player.start();
      lastContext()?.advance(into);
      log.length = 0;
      const stopping = player.stop();
      lastContext()?.advance(1);
      await stopping;
      expect([player.state(), log.slice(0, 3)]).toStrictEqual([{ kind: "stopped" }, [`gain cancel from ${String(1 + into)}`, `gain set ${String(level)} at ${String(1 + into)}`, `gain ramp to 0 at ${String(1 + into + fade)}`]]);
    }
  });

  test("silences at once a failure while the clock is no time, and closes", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const context = lastContext();
    if (context !== undefined) {
      context.currentTime = Number.NaN;
    }
    log.length = 0;
    workletNode("poyetik-engine")?.onprocessorerror?.();
    await flush();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "engine", detail: "Error: the engine processor failed" });
    expect(log).toStrictEqual(["gain cancel from 0", "gain value 0", "post stop", "disconnect poyetik-engine -> poyetik-tap", "close"]);
  });

  test.each(["suspended", "interrupted", "closed"] as const)("ends the fade out of a failure at once when the browser makes the context %s during it", async (state) => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    workletNode("poyetik-engine")?.onprocessorerror?.();
    await flush();
    expect(lastContext()?.state).toBe("running");
    lastContext()?.become(state);
    await flush();
    expect(lastContext()?.state).toBe("closed");
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "engine", detail: "Error: the engine processor failed" });
  });

  test("fails on the cause that came first when a failure's fade out cannot be scheduled, closing the context", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    FakeContext.refuses.add("fade");
    workletNode("poyetik-engine")?.onprocessorerror?.();
    await flush();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "engine", detail: "Error: the engine processor failed" });
    expect(lastContext()?.state).toBe("closed");
  });

  test("schedules no value that is no number: a gain taken as silence", async () => {
    const player = new EnginePlayer(playerOptions(SINE_440, CAPABLE, { gain: Number.NaN, fade: 0 }));
    await player.start();
    const stopping = player.stop();
    lastContext()?.advance(QUANTUM);
    await stopping;
    expect([player.state(), log.filter((line) => line.startsWith("gain ") || line.startsWith("clock stop"))]).toStrictEqual([
      { kind: "stopped" },
      ["gain cancel from 1", "gain set 0 at 1", "gain ramp to 0 at 1", "gain cancel from 1", "gain set 0 at 1", "gain ramp to 0 at 1", `clock stop at ${String(1 + QUANTUM)}`],
    ]);
  });

  test("never rejects when the fade out cannot be scheduled: fails, closing the context", async () => {
    const player = new EnginePlayer(playerOptions());
    await player.start();
    FakeContext.refuses.add("fade");
    await player.stop();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "device", detail: "InvalidStateError: cannot schedule" });
    expect(lastContext()?.state).toBe("closed");
  });

  test.each(["secure-context", "web-audio", "audio-worklet", "webassembly"] as const)("knows from the start that the browser lacks %s, and never starts", async (lacking) => {
    const environments: Record<Missing, Environment> = {
      "secure-context": { ...CAPABLE, isSecureContext: false },
      "web-audio": { isSecureContext: true },
      "audio-worklet": { ...CAPABLE, AudioWorkletNode: undefined },
      webassembly: { ...CAPABLE, WebAssembly: undefined },
    };
    const player = new EnginePlayer(playerOptions(SINE_440, environments[lacking]));
    const unsupported = player.state();
    expect(unsupported).toStrictEqual({ kind: "unsupported", lacking });
    await player.start();
    await player.stop();
    await player.resume();
    expect(player.state()).toBe(unsupported);
    expect(FakeContext.created).toHaveLength(0);
    expect(log).toStrictEqual([]);
  });

  test("fails on a download of bytes that are no module, a load, never cached: the next start downloads again and plays", async () => {
    for (const bytes of [new Uint8Array([1, 2, 3]), new TextEncoder().encode("<!doctype html><title>Not found</title>")]) {
      resetFakes();
      vi.stubGlobal("fetch", (url: string) => {
        log.push(`fetch ${url}`);
        return Promise.resolve({ ok: true, status: 200, arrayBuffer: () => Promise.resolve(bytes.slice().buffer) });
      });
      const player = new EnginePlayer(playerOptions());
      await player.start();
      expect(player.state()).toStrictEqual({ kind: "failed", cause: "load", detail: "Error: cannot load the engine from engine.wasm (not a WebAssembly module)" });
      stubFetch();
      await player.start();
      expect(player.state()).toStrictEqual({ kind: "playing" });
      expect(log.filter((entry) => entry.startsWith("fetch"))).toStrictEqual(["fetch engine.wasm", "fetch engine.wasm"]);
    }
  });

  test("fails on a download whose body fails, a load naming the URL, its error the cause (sixth deep review of visual block 2)", async () => {
    vi.stubGlobal("fetch", () => Promise.resolve({ ok: true, status: 200, arrayBuffer: () => Promise.reject(new TypeError("network error")) }));
    const player = new EnginePlayer(playerOptions());
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "load", detail: "Error: cannot load the engine from engine.wasm, caused by TypeError: network error" });
  });

  test("fails on a module this browser cannot compile, its environment, forgetting its bytes: the next start downloads again", async () => {
    vi.stubGlobal("fetch", (url: string) => {
      log.push(`fetch ${url}`);
      return Promise.resolve({ ok: true, status: 200, arrayBuffer: () => Promise.resolve(new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0xff]).buffer) });
    });
    const player = new EnginePlayer(playerOptions());
    await player.start();
    const failed = player.state();
    assert(failed.kind === "failed", "failed");
    expect(failed.cause).toBe("module");
    expect(failed.detail).toMatch(/^ModuleError: not an engine module: cannot be compiled: CompileError: /u);
    stubFetch();
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "playing" });
    expect(log.filter((entry) => entry.startsWith("fetch"))).toStrictEqual(["fetch engine.wasm", "fetch engine.wasm"]);
  });

  test("fails on a download the network refuses, naming what it could not load", async () => {
    vi.stubGlobal("fetch", () => Promise.reject(new TypeError("Failed to fetch")));
    const player = new EnginePlayer(playerOptions());
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "load", detail: "Error: cannot load the engine from engine.wasm, caused by TypeError: Failed to fetch" });
  });

  test("fails when the processors cannot be loaded: a download", async () => {
    vi.stubGlobal("AudioContext", class extends FakeContext {
      /** A worklet whose module cannot be loaded. */
      override readonly audioWorklet = { addModule: () => Promise.reject(new Error("no module")) };
    });
    const player = new EnginePlayer(playerOptions());
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "load", detail: "Error: cannot load the processors from processors.js: Error: no module" });
  });

  test("fails when the audio device cannot start: the device", async () => {
    const player = new EnginePlayer(playerOptions());
    FakeContext.refuses.add("resume");
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "failed", cause: "device", detail: "InvalidStateError: closing" });
  });
});

describe("EnginePlayer at the rate of the device", () => {
  test.each([3_000, ENGINE_RATES.min - 1, ENGINE_RATES.max + 1, 768_000, Number.NaN, 0, -0, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY])("plays a device at %d Hz, outside the engine's rates, at 48 kHz: the browser resamples", async (rate) => {
    FakeContext.rate = rate;
    const player = new EnginePlayer(playerOptions());
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "playing" });
    expect(player.latest()?.rate).toBe(48_000);
    expect(FakeContext.created.map((context) => [context.sampleRate, context.state])).toStrictEqual([
      [rate, "closed"],
      [48_000, "running"],
    ]);
  });

  test("plays at 48 kHz even when the device context cannot be closed", async () => {
    FakeContext.rate = 768_000;
    FakeContext.refuses.add("close");
    const player = new EnginePlayer(playerOptions());
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "playing" });
    expect(player.latest()?.rate).toBe(48_000);
  });

  test("knows the rates of the engine: its limits are those of the test matrix, and the engine refuses beyond them", async () => {
    expect([ENGINE_RATES.min, ENGINE_RATES.max]).toStrictEqual([Math.min(...SAMPLE_RATES), Math.max(...SAMPLE_RATES)]);
    const wasm = (): ArrayBuffer => WASM.buffer.slice(WASM.byteOffset, WASM.byteOffset + WASM.byteLength);
    for (const rate of [ENGINE_RATES.min, ENGINE_RATES.max]) {
      expect((await loadPatch(wasm(), SINE_440, rate)).rate).toBe(rate);
    }
    for (const rate of [ENGINE_RATES.min - 1, ENGINE_RATES.max + 1]) {
      await expect(loadPatch(wasm(), SINE_440, rate)).rejects.toThrow(new Error(`invalid sample rate: ${String(rate)} Hz (supported: 8000 to 384000 Hz)`));
    }
  });

  test.each(SAMPLE_RATES)("plays at %i Hz, the rate of its context, never a default", async (rate) => {
    FakeContext.rate = rate;
    const player = new EnginePlayer(playerOptions());
    await player.start();
    expect(player.state()).toStrictEqual({ kind: "playing" });
    expect(player.latest()?.rate).toBe(rate);
  });
});

describe("missing", () => {
  test.each([
    [CAPABLE, undefined],
    [{ ...CAPABLE, isSecureContext: false }, "secure-context"],
    [{ isSecureContext: true }, "web-audio"],
    [{ ...CAPABLE, AudioWorkletNode: undefined }, "audio-worklet"],
    [{ ...CAPABLE, WebAssembly: undefined }, "webassembly"],
  ] as const)("finds what %o lacks: %s", (environment, expected) => {
    expect(missing(environment)).toBe(expected);
  });

  test("explains every lack and every failure, differently, with what to do", () => {
    // A record: a new member of either union without its expected text does not compile.
    const expected: Record<Missing | Failure, string> = {
      "secure-context": "Audio needs a secure page: open this page over HTTPS (or from localhost).",
      "web-audio": "This browser cannot play audio from a page (no Web Audio). Try a recent Chrome, Firefox, Safari or Edge.",
      "audio-worklet": "This browser cannot run the engine in real time (no AudioWorklet). Try a recent Chrome, Firefox, Safari or Edge.",
      webassembly: "This browser cannot run the engine (no WebAssembly). Try a recent Chrome, Firefox, Safari or Edge.",
      load: "Could not load the audio engine. Press Start to try again; if it fails again, check your connection.",
      module: "This browser could not compile the audio engine. Press Start to try again; if it fails again, try another browser or device.",
      engine: "The audio engine stopped on an error. Press Start to try again; if it happens again, its details say what failed.",
      device: "The browser could not play audio on this device: check the sound output. Press Start to try again; if it fails again, try another browser or device.",
    };
    for (const [problem, text] of Object.entries(expected)) {
      expect(isProblem(problem) ? explain(problem) : undefined).toBe(text);
    }
    expect(new Set(Object.values(expected)).size).toBe(Object.keys(expected).length);
  });
});

describe("the fake gain", () => {
  test("holds the values its events give at its context's time, ramping linearly from the event before, as a browser's does", () => {
    const context = new FakeContext();
    const node = new FakeGainNode(context, { gain: 0.75 });
    const param = node.gain;
    expect([param.value, param.at(5)]).toStrictEqual([0.75, 0.75]);
    node.gain.setValueAtTime(0, 1);
    node.gain.linearRampToValueAtTime(0.5, 1.5);
    // Before its first event, the value it had; then each event's, and the ramp between.
    expect([0.5, 1, 1.25, 1.5, 2].map((time) => param.at(time))).toStrictEqual([0.75, 0, 0.25, 0.5, 0.5]);
    // A ramp with no event before it runs from the value at time 0.
    const fresh = new FakeGainNode(context, { gain: 1 });
    fresh.gain.linearRampToValueAtTime(0, 4);
    expect([1, 2, 3, 4].map((time) => fresh.gain.at(time))).toStrictEqual([0.75, 0.5, 0.25, 0]);
    // Cancelled from a time, the events from it on are gone.
    node.gain.cancelScheduledValues(1.25);
    expect(param.at(2)).toBe(0);
    // The value read is the one at the context's time (1 s when created): it follows the clock.
    node.gain.linearRampToValueAtTime(1, 2);
    expect(node.gain.value).toBe(0);
    context.state = "running";
    context.advance(0.5);
    expect(node.gain.value).toBe(0.5);
    // Set at once, every event is dropped.
    node.gain.value = 0.25;
    expect([param.at(0), param.at(2)]).toStrictEqual([0.25, 0.25]);
  });
});

describe("the fake context", () => {
  test("closes as browsers do (measured in Chrome 157 and Firefox 134, 2026-11-12, and as the Web Audio specification queues it): its promise settles, then statechange fires in a later task, and a second close rejects", async () => {
    const context = new FakeContext();
    const seen: string[] = [];
    context.addEventListener("statechange", (event: Event) => {
      seen.push(`${event.type} ${context.state}`);
    });
    const closing = context.close();
    seen.push("returned");
    await closing;
    seen.push("settled");
    await new Promise((resolve) => setImmediate(resolve));
    expect(seen).toStrictEqual(["returned", "settled", "statechange closed"]);
    await expect(context.close()).rejects.toThrow(new DOMException("already closed", "InvalidStateError"));
    expect(seen).toHaveLength(3);
  });
});

describe("EnginePlayer's fade", () => {
  test("refuses a fade that is no finite duration of at least 0, NaN and a negative one included", () => {
    for (const fade of [-0.02, -Number.MIN_VALUE, Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
      expect(() => new EnginePlayer(playerOptions(SINE_440, CAPABLE, { fade })), String(fade)).toThrow(new RangeError(`a fade of ${String(fade)} s is no finite duration of at least 0`));
    }
    for (const fade of [0, -0, Number.MAX_VALUE]) {
      expect(new EnginePlayer(playerOptions(SINE_440, CAPABLE, { fade })).state(), String(fade)).toStrictEqual({ kind: "stopped" });
    }
  });
});

describe("EnginePlayer's history", () => {
  test("refuses a history that keeps no sample at the lowest rate of a session, NaN included", () => {
    // Under half a sample at 8 kHz rounds to none; one sample is kept.
    for (const historySeconds of [0, -1, 1 / 16_001, Number.NaN]) {
      expect(() => new EnginePlayer(playerOptions(SINE_440, CAPABLE, { historySeconds })), String(historySeconds)).toThrow(
        new RangeError(`a history of ${String(historySeconds)} s keeps no sample at 8000 Hz`),
      );
    }
    expect(new EnginePlayer(playerOptions(SINE_440, CAPABLE, { historySeconds: 1 / 8_000 })).state()).toStrictEqual({ kind: "stopped" });
  });

  test("refuses a history of more than 2^24 samples at the highest rate of a session, infinity included", () => {
    expect(HISTORY_LIMIT).toBe(2 ** 24);
    // One sample past the limit at 384 kHz, then no bound at all.
    for (const historySeconds of [(2 ** 24 + 1) / 384_000, Number.POSITIVE_INFINITY]) {
      expect(() => new EnginePlayer(playerOptions(SINE_440, CAPABLE, { historySeconds })), String(historySeconds)).toThrow(
        new RangeError(`a history of ${String(historySeconds)} s keeps more than 16777216 samples at 384000 Hz`),
      );
    }
    expect(new EnginePlayer(playerOptions(SINE_440, CAPABLE, { historySeconds: 2 ** 24 / 384_000 })).state()).toStrictEqual({ kind: "stopped" });
  });

  test.each([false, true])("closes the context it opened when the session cannot be set up on it, failing as the device, even when the close is refused: %s", async (unclosable) => {
    FakeContext.refuses.add("gain");
    if (unclosable) {
      FakeContext.refuses.add("close");
    }
    // Asked once; a refused close is dropped, never an unhandled rejection the runner would report.
    const closes = vi.spyOn(FakeContext.prototype, "close");
    const player = new EnginePlayer(playerOptions());
    await player.start();
    await flush();
    expect([player.state(), closes.mock.calls.length, FakeContext.created.map((context) => context.state)]).toStrictEqual([
      { kind: "failed", cause: "device", detail: "NotSupportedError: no gain" },
      1,
      [unclosable ? "suspended" : "closed"],
    ]);
  });
});
