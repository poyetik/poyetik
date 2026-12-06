/** Entry point of `pnpm test:ir`: builds each engine module with the IR of its crates emitted, for the zero tests gate (see `@poyetik/wasm-build`). */
import { guardStdout, irMain } from "@poyetik/wasm-build/cli";
import { PROCESS_IO } from "@poyetik/wasm-build/io";
import { ENGINE_MODULES } from "./module.ts";

guardStdout(process.stdout, PROCESS_IO.err, (code) => {
  process.exitCode = code;
});
process.exitCode = irMain(PROCESS_IO, process.argv.slice(2), ENGINE_MODULES);
