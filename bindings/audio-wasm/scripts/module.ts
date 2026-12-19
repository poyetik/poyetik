/** The engine's WebAssembly modules, as `@poyetik/wasm-build` builds them into `dist/`. */
import type { Modules } from "@poyetik/wasm-build/cli";
import type { WasmModule } from "@poyetik/wasm-build/wasm";
import { DEFAULT_ENGINE_BLOCK, ENGINE_BLOCKS, type EngineBlock } from "../ts/blocks.ts";

/**
 * The engine module of the engine block of `block` frames, built by the `audio-wasm` crate
 * for the size its build names (`POYETIK_ENGINE_BLOCK`; a module built for a size outside
 * `audio_core::ENGINE_BLOCKS` does not compile, and each module reports its own,
 * `engine_block_size`, checked by the unit tests) and copied to `dist/engine-<block>.wasm`,
 * the default size's to `dist/engine.wasm` too.
 */
function engineModule(block: EngineBlock): WasmModule {
  return {
    package: "audio-wasm",
    label: `engine module of ${String(block)}-frame engine blocks`,
    file: `engine-${String(block)}.wasm`,
    ...(block === DEFAULT_ENGINE_BLOCK ? { copies: ["engine.wasm"] } : {}),
    env: { POYETIK_ENGINE_BLOCK: String(block) },
  };
}

/**
 * The engine modules, one per engine block of `ENGINE_BLOCKS` (`ts/blocks.ts`): the default
 * size's first, the package's default module (`pnpm build:wasm --default`), then the others,
 * smallest first.
 */
export const ENGINE_MODULES: Modules = [engineModule(DEFAULT_ENGINE_BLOCK), ...ENGINE_BLOCKS.filter((block) => block !== DEFAULT_ENGINE_BLOCK).map(engineModule)];

/** This package's name, as its manifest gives it (held equal by test/scripts.test.ts, whose hints find the package by it): the usage and hints of its scripts name it, so that they run from any directory of the workspace. */
export const PACKAGE_NAME = "@poyetik/audio-wasm";
