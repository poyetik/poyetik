// Allocation tests: run alone (pnpm test:allocation), without the coverage or mutation
// instrumentation, which allocates by itself and would hide or fake the result.
import { collections, repeat } from "@poyetik/config/collections";
import { expect, test } from "vitest";
import { SampleHistory } from "../../src/history.ts";
import { RENDER_QUANTUM } from "../../src/audio-clock.ts";

/** The samples of a render quantum, as the tap gives them. */
const QUANTUM = new Float32Array(RENDER_QUANTUM).map((_sample, index) => Math.sin(index / 7));

/** The last object made by the control: stored, so that no tier can optimize it away. */
let kept: object = {};

/** 500 000 render quanta: 64 000 000 samples, over 22 minutes of sound at 48 kHz. */
const PUSHES = 500_000;

test("the count sees garbage: one object per render quantum pushed collects", () => {
  const history = new SampleHistory(4096);
  const before = kept;
  expect(
    collections(() => {
      repeat(PUSHES, () => {
        history.push(QUANTUM);
        kept = {};
      });
    }),
  ).toBeGreaterThan(0);
  expect(kept).not.toBe(before);
});

test.each([1, 4096, RENDER_QUANTUM * 2 + 1])("pushing render quanta into a history of %i samples does not allocate: no garbage collection", (size) => {
  const history = new SampleHistory(size);
  // Warm up first: compiling the code allocates once.
  repeat(10_000, () => {
    history.push(QUANTUM);
  });
  expect(
    collections(() => {
      repeat(PUSHES, () => {
        history.push(QUANTUM);
      });
    }),
  ).toBe(0);
  // The ring kept the last samples pushed, oldest first.
  const last = Math.min(size, RENDER_QUANTUM);
  expect([...history.snapshot().subarray(size - last)]).toStrictEqual([...QUANTUM.subarray(RENDER_QUANTUM - last)]);
});
