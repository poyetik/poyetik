/** The page module, as `@poyetik/wasm-build` builds it into `dist/`. */
import type { WasmModule } from "@poyetik/wasm-build/wasm";

/** The page module: built by the `web-page` crate, copied to `dist/page.wasm`. */
export const PAGE_MODULE: WasmModule = { package: "web-page", label: "page module", file: "page.wasm" };

/** This package's name, as its manifest gives it (held equal by test/scripts.test.ts, whose hints find the package by it): the usage and hints of its scripts name it, so that they run from any directory of the workspace. */
export const PACKAGE_NAME = "@poyetik/web-page";
