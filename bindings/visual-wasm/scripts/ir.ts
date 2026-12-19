/** Entry point of `pnpm test:ir`: builds the visual module with the IR of its crates emitted, for the zero tests gate (see `@poyetik/wasm-build`). */
import { irMain, runEntryPoint } from "@poyetik/wasm-build/cli";
import { PROCESS_ENTRY, PROCESS_IO } from "@poyetik/wasm-build/io";
import { PACKAGE_NAME, VISUAL_MODULE } from "./module.ts";

runEntryPoint(PROCESS_ENTRY, () => irMain(PROCESS_IO, process.argv.slice(2), [VISUAL_MODULE], PACKAGE_NAME));
