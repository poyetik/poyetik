/** The visual library's WebAssembly module, as `@poyetik/wasm-build` builds it into `dist/`. */
import type { WasmModule } from "@poyetik/wasm-build/wasm";

/** The visual module: built by the `visual-wasm` crate, copied to `dist/visual.wasm`. */
export const VISUAL_MODULE: WasmModule = { package: "visual-wasm", label: "visual module", file: "visual.wasm" };

/** This package's name, as its manifest gives it (held equal by test/scripts.test.ts, whose hints find the package by it): the usage and hints of its scripts name it, so that they run from any directory of the workspace. */
export const PACKAGE_NAME = "@poyetik/visual-wasm";
