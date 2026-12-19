/** Entry point of `pnpm test:ir`: builds each engine module with the IR of its crates emitted, for the zero tests gate (see `@poyetik/wasm-build`). */
import { irMain, runEntryPoint } from "@poyetik/wasm-build/cli";
import { PROCESS_ENTRY, PROCESS_IO } from "@poyetik/wasm-build/io";
import { ENGINE_MODULES, PACKAGE_NAME } from "./module.ts";

runEntryPoint(PROCESS_ENTRY, () => irMain(PROCESS_IO, process.argv.slice(2), ENGINE_MODULES, PACKAGE_NAME));
