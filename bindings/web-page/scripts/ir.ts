/** Entry point of `pnpm test:ir`: builds the page module with the IR of its crates emitted, for the zero tests gate (see `@poyetik/wasm-build`). */
import { irMain, runEntryPoint } from "@poyetik/wasm-build/cli";
import { PROCESS_ENTRY, PROCESS_IO } from "@poyetik/wasm-build/io";
import { PACKAGE_NAME, PAGE_MODULE } from "./module.ts";

runEntryPoint(PROCESS_ENTRY, () => irMain(PROCESS_IO, process.argv.slice(2), [PAGE_MODULE], PACKAGE_NAME));
