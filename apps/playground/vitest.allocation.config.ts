import { defineConfig } from "vitest/config";

// The allocation tests of the playground, run without coverage or mutation instrumentation:
// both allocate on their own, which would make "no garbage collection" unmeasurable.
// `--expose-gc` lets a test start from a fully collected heap; `--max-semi-space-size=1`
// keeps the young generation at 1 MB, so that little garbage is enough to cause a collection
// (each test's control proves it is seen). V8 with every tier only: the history runs on the
// main thread, whose code is optimized as it runs, never on the audio thread, and V8's
// interpreter boxes every binary32 sample it reads in a heap number (1006 collections over
// 500 000 render quanta, measured 2026-12-19), which only a native copy would avoid.
export default defineConfig({
  test: {
    // Refuse `.only` locally too: Vitest allows it unless `CI` is set.
    allowOnly: false,
    include: ["test/allocation/*.alloc.ts"],
    pool: "forks",
    execArgv: ["--expose-gc", "--max-semi-space-size=1"],
  },
});
