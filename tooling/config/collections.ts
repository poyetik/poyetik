// Counting garbage collections, for every package's allocation tests: run without the
// coverage or mutation instrumentation, which allocates by itself and would hide or fake the
// result, under Node with `--expose-gc` and a small young generation
// (`--max-semi-space-size=1`), so that little garbage is enough to cause a collection.
import { GCProfiler } from "node:v8";

/**
 * Counts the garbage collections `action` causes, from a fully collected heap: V8's
 * profiler records each collection between its start and its stop, synchronously, so the
 * count waits on nothing (as a `PerformanceObserver`, which reports them later, would).
 * @throws {Error} when Node runs without `--expose-gc`, which the full collection needs, naming
 * the command that runs every package's allocation tests under it.
 */
export function collections(action: () => void): number {
  // Start from a fully collected heap: garbage left by earlier code must not be collected
  // during `action`.
  const collect: unknown = Reflect.get(globalThis, "gc");
  if (typeof collect !== "function") {
    throw new Error("collections needs Node run with --expose-gc (see: pnpm -r test:allocation)");
  }
  Reflect.apply(collect, undefined, []);
  const profiler = new GCProfiler();
  profiler.start();
  action();
  return profiler.stop().statistics.length;
}

/** Calls `action` `times` times. */
export function repeat(times: number, action: () => void): void {
  for (let index = 0; index < times; index += 1) {
    action();
  }
}
