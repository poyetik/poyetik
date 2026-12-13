import { afterEach, describe, expect, test, vi } from "vitest";
import { PAGE_CLOCK, coveringRamp, middlesOf, renderBlocks, runsOf, stampRamp, stepper, timeEach, timeRuns, timeWatched, timed, watchedPatch, type Clock } from "../e2e/site/timing.ts";
import { ENGINE_BLOCKS } from "../ts/blocks.ts";

/** A fake clock that advances by `step` milliseconds at each reading, from 100 (not 0, so that a sum is not a difference). */
function steps(step: number): Clock & { readings: number } {
  let now = 100 - step;
  const clock = Object.assign(
    (): number => {
      clock.readings += 1;
      now += step;
      return now;
    },
    { readings: 0 },
  );
  return clock;
}

/** A fake engine of `channels` channels and blocks of `blockSize` frames (64 unless given) that records the outputs of every render. */
function engine(
  channels: number,
  blockSize = 64,
): { readonly channels: number; readonly blockSize: number; readonly rendered: (readonly Float32Array[])[]; render: (outputs: Float32Array[]) => void } {
  const rendered: (readonly Float32Array[])[] = [];
  return {
    channels,
    blockSize,
    rendered,
    render: (outputs) => {
      for (const output of outputs) {
        output.fill(rendered.length + 1);
      }
      rendered.push([...outputs]);
    },
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("the bench page's timing", () => {
  test("reads the number of runs from the address: one when absent, else a positive whole number", () => {
    expect(runsOf("")).toBe(1);
    expect(runsOf("?case=sine-440")).toBe(1);
    expect(runsOf("?case=sine-440&runs=20")).toBe(20);
    expect(runsOf("?runs=1")).toBe(1);
    for (const runs of ["abc", "0", "-1", "1.5", "", "1e3", " 2", "0x10"]) {
      expect(() => runsOf(`?runs=${runs}`)).toThrow(new RangeError(`runs=${runs} is not a positive whole number`));
    }
  });

  test("renders a number of 64-frame blocks in 128-frame quanta, into one output per channel and at least one", () => {
    for (const [channels, outputs] of [
      [0, 1],
      [1, 1],
      [2, 2],
    ] as const) {
      const fake = engine(channels);
      renderBlocks(fake, 8);
      expect(fake.rendered).toHaveLength(4);
      expect(fake.rendered.map((rendered) => rendered.map((output) => output.length))).toStrictEqual(Array.from({ length: 4 }, () => Array.from({ length: outputs }, () => 128)));
      expect(new Set(fake.rendered.flat()).size).toBe(outputs);
    }
    const one = engine(1);
    renderBlocks(one, 2);
    expect(one.rendered).toHaveLength(1);
    const none = engine(1);
    renderBlocks(none, 0);
    expect(none.rendered).toHaveLength(0);
    for (const blocks of [1, 7, -2, 2.5]) {
      expect(() => { renderBlocks(engine(1), blocks); }).toThrow(new RangeError(`${String(blocks)} blocks of 64 frames are not a whole number of 128-frame quanta`));
    }
  });

  test("renders the frames of a number of the engine's own blocks, never of an engine block it assumes", () => {
    for (const [blockSize, blocks, quanta] of [
      [32, 16, 4],
      [64, 16, 8],
      [128, 16, 16],
      [256, 16, 32],
      [48, 8, 3],
      [1, 384, 3],
    ] as const) {
      const fake = engine(2, blockSize);
      renderBlocks(fake, blocks);
      expect(fake.rendered).toHaveLength(quanta);
    }
    for (const [blockSize, blocks] of [
      [48, 1],
      [32, 3],
      [256, 0.25],
      [1, 127],
    ] as const) {
      expect(() => {
        renderBlocks(engine(1, blockSize), blocks);
      }).toThrow(new RangeError(`${String(blocks)} blocks of ${String(blockSize)} frames are not a whole number of 128-frame quanta`));
    }
  });

  test("gives the last quantum its first output rendered, zeros when it renders none", () => {
    const fake = engine(2);
    expect(Array.from(renderBlocks(fake, 8))).toStrictEqual(Array.from({ length: 128 }, () => 4));
    expect(Array.from(renderBlocks(engine(1), 0))).toStrictEqual(Array.from({ length: 128 }, () => 0));
  });

  test("sizes a ramp to last at least every frame asked, by a whole microsecond at most more", () => {
    for (const [frames, rate, microseconds] of [
      [48_000, 48_000, 1_000_000n],
      [1, 48_000, 21n],
      [65_536 * 64, 48_000, 87_381_334n],
      [65_536 * 64, 8000, 524_288_000n],
      [3, 44_100, 69n],
      [1, 1, 1_000_000n],
    ] as const) {
      expect(coveringRamp(frames, rate)).toBe(microseconds);
      // An independent check: the ramp lasts the frames, and a microsecond less does not.
      expect(microseconds * BigInt(rate) >= BigInt(frames) * 1_000_000n).toBe(true);
      expect((microseconds - 1n) * BigInt(rate) < BigInt(frames) * 1_000_000n).toBe(true);
    }
    for (const [frames, rate] of [
      [0, 48_000],
      [1.5, 48_000],
      [-1, 48_000],
      [1, 0],
      [1, 44_100.5],
      [Number.MAX_SAFE_INTEGER + 1, 48_000],
    ] as const) {
      expect(() => coveringRamp(frames, rate)).toThrow(new RangeError(`no ramp lasts ${String(frames)} frames at ${String(rate)} Hz: both are positive whole numbers`));
    }
  });

  test("stamps a parameter's ramp at frame 0 through the parameter it resolves", () => {
    const calls: unknown[] = [];
    const fake = {
      param: (box: number, name: Uint8Array): string => {
        calls.push(["param", box, new TextDecoder().decode(name)]);
        return `handle of ${String(box)}`;
      },
      change: (handle: string, frame: bigint, value: number, ramp?: bigint): void => {
        calls.push(["change", handle, frame, value, ramp]);
      },
    };
    stampRamp(fake, { kind: "ramp", box: 7, name: "frequency", value: 880 }, 87_381_334n);
    expect(calls).toStrictEqual([
      ["param", 7, "frequency"],
      ["change", "handle of 7", 0n, 880, 87_381_334n],
    ]);
  });

  test("finds the middle of each block that starts in a quantum, for blocks shorter and longer than a quantum", () => {
    expect(middlesOf(0, 64)).toStrictEqual([
      { block: 0, frame: 32n },
      { block: 1, frame: 96n },
    ]);
    expect(middlesOf(3, 64)).toStrictEqual([
      { block: 6, frame: 416n },
      { block: 7, frame: 480n },
    ]);
    expect(middlesOf(0, 128)).toStrictEqual([{ block: 0, frame: 64n }]);
    // A block of 256 frames renders whole at the quantum holding its first frame: its middle,
    // frame 128, is stamped before quantum 0, not before quantum 1, which it would follow.
    expect([0, 1, 2, 3].map((quantum) => middlesOf(quantum, 256))).toStrictEqual([[{ block: 0, frame: 128n }], [], [{ block: 1, frame: 384n }], []]);
    expect(middlesOf(5, 32)).toStrictEqual([
      { block: 20, frame: 656n },
      { block: 21, frame: 688n },
      { block: 22, frame: 720n },
      { block: 23, frame: 752n },
    ]);
    // A block of 512 frames: block 0's middle, frame 256, before quantum 0; block 1's before quantum 4.
    expect([0, 1, 2, 3, 4, 5].map((quantum) => middlesOf(quantum, 512))).toStrictEqual([[{ block: 0, frame: 256n }], [], [], [], [{ block: 1, frame: 768n }], []]);
  });

  test.each(ENGINE_BLOCKS)("stamps each block's middle once, before the quantum that renders the block, with blocks of %i frames", (blockSize) => {
    // The engine renders a block when its first frame is output (renderBlocks), so a step
    // stamped later lands in the next block: each block's middle comes exactly once, from
    // the quantum holding its first frame, computed here from the frames alone.
    const blocks = 8;
    const quanta = (blocks * blockSize) / 128;
    const stamped = Array.from({ length: quanta }, (_entry, quantum) => middlesOf(quantum, blockSize).map(({ block, frame }) => ({ quantum, block, frame })));
    expect(stamped.flat()).toStrictEqual(
      Array.from({ length: blocks }, (_entry, block) => ({ quantum: Math.floor((block * blockSize) / 128), block, frame: BigInt(block * blockSize + blockSize / 2) })),
    );
  });

  test("steps a parameter in the middle of each block the quantum about to render starts, to its values in turn, resolving it once", () => {
    const calls: unknown[] = [];
    const fake = {
      param: (box: number, name: Uint8Array): string => {
        calls.push(["param", box, new TextDecoder().decode(name)]);
        return "handle";
      },
      change: (handle: string, frame: bigint, value: number, ramp?: bigint): void => {
        calls.push(["change", handle, frame, value, ramp]);
      },
    };
    const before = stepper(fake, { kind: "steps", box: 3, name: "frequency", values: [220, 880] }, 64);
    expect(calls).toStrictEqual([["param", 3, "frequency"]]);
    before(0);
    before(1);
    expect(calls.slice(1)).toStrictEqual([
      ["change", "handle", 32n, 220, 0n],
      ["change", "handle", 96n, 880, 0n],
      ["change", "handle", 160n, 220, 0n],
      ["change", "handle", 224n, 880, 0n],
    ]);
  });

  test("calls what comes before each quantum, with the quantum, before rendering it", () => {
    const fake = engine(1);
    const seen: number[] = [];
    renderBlocks(fake, 4, (quantum) => {
      seen.push(quantum, fake.rendered.length);
    });
    expect(seen).toStrictEqual([0, 0, 1, 1]);
  });

  test("watches a box of a patch through a dac~ it adds, under an id no box holds", () => {
    expect(JSON.parse(watchedPatch('{"format":1,"nodes":[{"id":1,"box":"osc~","params":{"frequency":440}}],"connections":[]}', 1))).toStrictEqual({
      format: 1,
      nodes: [
        { id: 1, box: "osc~", params: { frequency: 440 } },
        { id: 2, box: "dac~" },
      ],
      connections: [{ from: [1, 0], to: [2, 0] }],
    });
    expect(JSON.parse(watchedPatch('{"format":1,"nodes":[{"id":9,"box":"a"},{"id":4,"box":"b"}],"connections":[{"from":[4,0],"to":[9,1]}]}', 4))).toStrictEqual({
      format: 1,
      nodes: [
        { id: 9, box: "a" },
        { id: 4, box: "b" },
        { id: 10, box: "dac~" },
      ],
      connections: [
        { from: [4, 0], to: [9, 1] },
        { from: [4, 0], to: [10, 0] },
      ],
    });
    for (const [text, box] of [
      ["[]", 1],
      ['{"nodes":[],"connections":[]}', 1],
      ['{"nodes":[{"id":1}],"connections":{}}', 1],
      ['{"nodes":[{"id":"1"}],"connections":[]}', 1],
      ['{"nodes":[1],"connections":[]}', 1],
      ['{"nodes":[{"id":1}],"connections":[]}', 2],
      ["null", 1],
      ["1", 1],
      ['"nodes"', 1],
      ['{"nodes":[null],"connections":[]}', 1],
      ['{"nodes":[{"id":1},{"id":"2"}],"connections":[]}', 1],
      ['{"nodes":[{"id":1},{}],"connections":[]}', 1],
    ] as const) {
      expect(() => watchedPatch(text, box)).toThrow(new TypeError(`no box ${String(box)} to watch in ${text}`));
    }
  });

  /**
   * A fake engine of one channel, the patch it was made for named, that renders the sum of
   * the values stamped on it so far for box 1's frequency at every frame, so that a drive
   * changes what it renders only through the handle it resolved; of blocks of `blockSize`
   * frames (64 unless given), each frame a change is stamped at pushed to `frames`.
   */
  const driven = (patch: string, made: string[], blockSize = 64, frames: bigint[] = []) => {
    made.push(patch);
    let sum = 0;
    return {
      channels: 1,
      blockSize,
      render: (outputs: Float32Array[]): void => {
        outputs[0]?.fill(sum + 1);
      },
      param: (box: number, name: Uint8Array): string => `${String(box)} ${new TextDecoder().decode(name)}`,
      // Only a change of the parameter the timing resolved counts.
      change: (handle: string, frame: bigint, value: number): void => {
        frames.push(frame);
        sum += handle === "1 frequency" ? value : 0;
      },
    };
  };

  test("times fresh engines with their ramp stamped, counts each run's stamps, and hears the watched box driven and steady", () => {
    const made: string[] = [];
    const watched = timeWatched(2, steps(3), 4, 8000, (patch) => driven(patch, made), { kind: "ramp", box: 1, name: "frequency", value: 880 });
    // One warm-up run, not counted, then two timed runs, each a fresh engine of the timed
    // patch; then the watched patch, driven, then steady.
    expect(made).toStrictEqual(["timed", "timed", "timed", "watched", "watched"]);
    expect(watched.times).toStrictEqual([3, 3]);
    expect(watched.stamped).toStrictEqual([1, 1]);
    expect(watched.heard).toStrictEqual(Array.from({ length: 128 }, () => 881));
    expect(watched.steady).toStrictEqual(Array.from({ length: 128 }, () => 1));
  });

  test("steps the timed engines at each block's middle, counting one stamp a block, and hears the steps", () => {
    const made: string[] = [];
    const watched = timeWatched(1, steps(2), 4, 8000, (patch) => driven(patch, made), { kind: "steps", box: 1, name: "frequency", values: [220, 880] });
    expect(made).toStrictEqual(["timed", "timed", "watched", "watched"]);
    expect(watched.stamped).toStrictEqual([4]);
    // Its last quantum renders blocks 2 and 3, after the steps of blocks 0 to 3 were stamped
    // before their quanta: 220 + 880 + 220 + 880.
    expect(watched.heard).toStrictEqual(Array.from({ length: 128 }, () => 2201));
    expect(watched.steady).toStrictEqual(Array.from({ length: 128 }, () => 1));
  });

  test.each(ENGINE_BLOCKS)("steps the timed engines at the middle of each of their own blocks, never of a block it assumes, with blocks of %i frames", (blockSize) => {
    const made: string[] = [];
    const frames: bigint[] = [];
    // Eight blocks, a whole number of 128-frame quanta at every engine block.
    const watched = timeWatched(1, steps(2), 8, 8000, (patch) => driven(patch, made, blockSize, patch === "timed" ? frames : []), {
      kind: "steps",
      box: 1,
      name: "frequency",
      values: [220, 880],
    });
    expect(watched.stamped).toStrictEqual([8]);
    // The warm-up run, then the timed one, each stamped at the middle of its blocks 0 to 7.
    const middles = [0, 1, 2, 3, 4, 5, 6, 7].map((block) => BigInt(block * blockSize + blockSize / 2));
    expect(frames).toStrictEqual([...middles, ...middles]);
  });

  test("times a steady setting with nothing stamped and nothing watched", () => {
    const made: string[] = [];
    const watched = timeWatched(2, steps(5), 4, 8000, (patch) => driven(patch, made), null);
    expect(made).toStrictEqual(["timed", "timed", "timed"]);
    expect(watched).toStrictEqual({ times: [5, 5], stamped: [0, 0], heard: [], steady: [] });
  });

  test("times an action by the clock read before and after it", () => {
    const clock = steps(5);
    let ran = 0;
    expect(
      timed(clock, () => {
        ran += 1;
      }),
    ).toBe(5);
    expect([ran, clock.readings]).toStrictEqual([1, 2]);
  });

  test("times each run after one warm-up run that is not counted", () => {
    const times = [9, 1, 2, 3];
    let calls = 0;
    expect(
      timeRuns(3, () => {
        calls += 1;
        return times[calls - 1] ?? -1;
      }),
    ).toStrictEqual([1, 2, 3]);
    expect(calls).toBe(4);
  });

  test("times each awaited run from its start to its end, and only then hands its result on", async () => {
    const clock = steps(2);
    const order: string[] = [];
    let started = 0;
    const times = await timeEach(
      3,
      clock,
      async () => {
        started += 1;
        order.push(`start ${String(started)}`);
        await Promise.resolve();
        return started;
      },
      (result) => order.push(`after ${String(result)} at ${String(clock.readings)}`),
    );
    expect(times).toStrictEqual([2, 2, 2]);
    expect(order).toStrictEqual(["start 1", "after 1 at 2", "start 2", "after 2 at 4", "start 3", "after 3 at 6"]);
    await expect(timeEach(0, clock, () => Promise.resolve(0), () => undefined)).resolves.toStrictEqual([]);
    await expect(timeEach(1, clock, () => Promise.reject(new Error("no ready")), () => undefined)).rejects.toThrow(new Error("no ready"));
  });

  test("reads the page's clock by default", () => {
    const fake = { now: () => 42.5 };
    vi.stubGlobal("performance", fake);
    expect(globalThis.performance).toBe(fake);
    expect(PAGE_CLOCK()).toBe(42.5);
  });
});
