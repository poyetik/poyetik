import { setFlagsFromString } from "node:v8";
import { runInNewContext } from "node:vm";
import { expect, test } from "vitest";
import { collections, repeat } from "../collections.ts";

// The tests run in worker threads (Stryker's), which refuse `--expose-gc` on their command line:
// the flag is set at run time instead, and V8's `gc` read from a context created after it.
setFlagsFromString("--expose-gc");
/** V8's full collection, as `--expose-gc` gives it. */
const GC: unknown = runInNewContext("gc");

/**
 * Runs `action` with a `gc` on the global object that records the count of arguments of each
 * call before collecting (none asks a full collection), then removes it; gives the records.
 */
function withGc(action: () => void): number[] {
  const calls: number[] = [];
  Reflect.set(globalThis, "gc", (...args: unknown[]) => {
    calls.push(args.length);
    if (typeof GC === "function") {
      Reflect.apply(GC, undefined, []);
    }
  });
  try {
    action();
  } finally {
    Reflect.deleteProperty(globalThis, "gc");
  }
  return calls;
}

test("counts the collections an allocating action causes, after one full collection", () => {
  expect(typeof GC).toBe("function");
  let kept: number[] = [];
  let counted = 0;
  const calls = withGc(() => {
    // About 64 MB of arrays of 8 numbers: the young generation fills and collects.
    counted = collections(() => {
      repeat(1_000_000, () => {
        kept = [kept.length, 1, 2, 3, 4, 5, 6, 7];
      });
    });
  });
  expect([calls, counted > 0]).toStrictEqual([[0], true]);
  expect(kept).toStrictEqual([8, 1, 2, 3, 4, 5, 6, 7]);
});

test("counts no collection for an action that allocates nothing", () => {
  let counted = -1;
  expect(
    withGc(() => {
      counted = collections(() => undefined);
    }),
  ).toStrictEqual([0]);
  expect(counted).toBe(0);
});

test("refuses to count without Node's gc, which a fully collected heap needs", () => {
  expect(Reflect.get(globalThis, "gc")).toBeUndefined();
  expect(() => collections(() => undefined)).toThrow(new Error("collections needs Node run with --expose-gc, as every package's test:allocation runs it"));
});

test("calls an action as many times as asked, and none for 0", () => {
  const calls: number[] = [];
  repeat(3, () => calls.push(calls.length));
  repeat(0, () => calls.push(-1));
  expect(calls).toStrictEqual([0, 1, 2]);
});
