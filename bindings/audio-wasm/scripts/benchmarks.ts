/** Entry point of `pnpm benchmarks:check` and of the bless `cargo xtask bless-benchmarks` runs: the benchmark command (see benchmarks/cli.ts) on the real process and files. */
import { runEntryPoint } from "@poyetik/wasm-build/cli";
import { PROCESS_ENTRY } from "@poyetik/wasm-build/io";
import { benchMain } from "../benchmarks/cli.ts";
import { BENCH_IO } from "../benchmarks/io.ts";

runEntryPoint({ ...PROCESS_ENTRY, err: BENCH_IO.err }, () => benchMain(BENCH_IO, process.argv.slice(2)));
