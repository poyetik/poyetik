# audio-wasm

The engine in browsers: a WebAssembly module (Rust crate `audio-wasm`) and its TypeScript glue (package `@poyetik/audio-wasm`). The package exports the browser API (`./web`, `./hash`, `./worklet`), the hand-made modules of the tests (`./testing/hand-made`, its one testing helper, served as its TypeScript source) and the engine modules: `./engine-<frames>.wasm`, one per engine block of `ENGINE_BLOCKS` (exported by `./web`, with its type `EngineBlock`; `ts/blocks.ts`, the one list the build and the tests read), and `./engine.wasm`, the default one (64 frames); a Node entry point comes with the SDK (#32 step 15), and the unit tests drive the module in Node through `ts/engine.ts` directly.

| Path | What |
|---|---|
| `src/` | The Rust crate: `ffi`, the exported C interface (the only `unsafe` of this package, checked with Miri), forwarding to the safe engine of `audio-host` (`crates/audio-host`) |
| `ts/engine.ts` | `WasmEngine`: one module instance, renders into buffers of any length, never ahead, in one render format: binary64 into `Float64Array`s, binary64 given as binary32 or binary32 into `Float32Array`s |
| `ts/abi.ts` | The one reader of the module's exported interface (its memory, its version, each function with its arity), shared by `WasmEngine` and the benchmarks' counted instance |
| `ts/protocol.ts` | What the main thread and the `AudioWorklet` processors agree on: the processors' names, the engine processor's options (checked when they arrive, `OptionsError`) and the messages between them |
| `ts/worklet/processors.ts` | The `AudioWorklet` processors: the engine, and a tap that posts its input to the main thread |
| `ts/web.ts` | Main-thread API: registering the processors, loading a patch in a precision (binary64 by default, binary32 as a setting; Web Audio is always given binary32), playing it in engine nodes, tapping and capturing what a Web Audio node outputs, rendering offline |
| `ts/testing/hand-made.ts` | Hand-made engine modules, encoded byte by byte with the bodies a test chooses (a trap, a block that moves, a report of replaced samples that counts on), for this package's tests and the playground's end-to-end tests: the one testing helper, `./testing/hand-made`, served as its source, never built into `dist/`, which only test code imports (the shared policy's `poyetik/test-code-imports`) |
| `ts/hash.ts` | The canonical render hash (`render-hash/2`) in TypeScript, independent of the Rust one |
| `gates/testing.ts` | The testing gate: the manifest exports exactly the testing helpers it lists (run over the package by `test/testing.test.ts`) |
| `test/` | Unit tests (Node, with the real module): every conformance case renders with its native reference hash, in every render format |
| `benchmarks/` | The cost benchmarks (`spec/benchmarks.md`), counted by the shared instrumenter of `@poyetik/wasm-build` (the WebAssembly instructions the module executes and the words its bulk memory instructions move): the benchmarks of every box in both precisions, of the plan's sums, of whole patches played and of building plans, the module's size, and their comparison with the baseline |
| `e2e/` | End-to-end tests: a test bench page rendering conformance cases offline and live, in both precisions, in Chromium, Firefox and Playwright's WebKit (desktop and iPhone sizes; not Safari); the page's parameters are listed in `e2e/site/harness.ts` |

```sh
pnpm check   # build, types, lint, unit tests at 100% coverage, benchmarks, no allocation while rendering, reproducible build, end-to-end tests
```

The engine output is the patch's samples through its output stage (`spec/engine-design.md`, decision 12): every non-finite sample replaced by zero and, by the engine (`WasmEngine.replaced`) and a live engine node (`RawHandlers.onReplaced`, which `LimitedHandlers` extends, at most once per `REPLACED_REPORT_SECONDS`, so that replacements of the last interval before the engine node stops may go untold), reported; `renderOffline` returns the samples only, without that report. In a protected stage, the output is limited from its first block, every sample at or below its ceiling (set in dBTP), its true peak between samples bounded for an in-band sine only (`spec/limitations.md`), and the engine refuses to switch it to raw; a switchable one starts raw and is switched live (`setProtected`). A render is raw by default (`RAW_OUTPUT`): a level above 1.0 is then kept, in the render hash and in an offline render, while a browser's audio output clips it; the playground plays protected (`PROTECTED_OUTPUT`).

The live end-to-end test runs a real `AudioContext`, muted: the engine output is captured before a zero gain.
The test bench (`e2e/site/`) shows its results as text, for Claude in Chrome too. It is a test bench, not a product page: it has no accessibility audit. Its query parameters, buttons and outputs, and `window.timeRendering`, are listed at the top of `e2e/site/harness.ts`. The end-to-end tests start it with `pnpm bench` on a free port; to open it yourself, choose a port:

```sh
pnpm build && ENGINE_WASM_E2E_PORT=4392 pnpm bench
```

then open http://localhost:4392/e2e/site/index.html?case=sine-440&precision=binary32 (the server answers only to `localhost` and `127.0.0.1` on that port).
