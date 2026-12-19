// The benchmark command (scripts/benchmarks.ts): `check` compares the instruction counts of the
// built engine module with the baseline and the n log n law, `bless` rewrites the baseline
// (run only through `cargo xtask bless-benchmarks`, in a commit that says why), and `profile`
// splits one benchmark's count by function, so that a count that moved is explained the day
// it moves (spec/benchmarks.md, "Explaining a count"). Everything
// it touches is injected, so that it is tested; the entry point wires the real process.
import { boundedLine, oneLine } from "@poyetik/config/one-line";
import { filteredCommand } from "@poyetik/wasm-build/cli";
import { profile, type FunctionCount, type Profile } from "@poyetik/wasm-build/profile";
import { PACKAGE_NAME } from "../scripts/module.ts";
import { countedEngine } from "./counter.ts";
import {
  BOX_BENCHMARKS,
  boxName,
  formatBaseline,
  measure,
  MIX_BENCHMARKS,
  mixName,
  MODULE_NAME,
  nLogNProblems,
  parseBaseline,
  parseThresholds,
  PATCH_BENCHMARKS,
  patchName,
  planName,
  PLAN_SIZES,
  regressions,
  runsOf,
  type BoxBenchmark,
  type Counts,
  type MixBenchmark,
  type PatchBenchmark,
  type Run,
} from "./suite.ts";

/** How a module is profiled: `@poyetik/wasm-build`'s {@link profile}, which the tests replace to check what the command makes of a profile. */
export type Profiler = (module: Uint8Array, count: (instrumented: Uint8Array<ArrayBuffer>) => bigint) => Profile;

/** What the command needs from the outside world. */
export interface BenchIo {
  /** The repository root, without a trailing slash. */
  readonly repository: string;
  /** Reads a file as bytes; throws when it cannot. */
  readonly read: (path: string) => Uint8Array;
  /** Writes a text file; throws when it cannot. */
  readonly write: (path: string, text: string) => void;
  /** Writes a line on stdout. */
  readonly out: (line: string) => void;
  /** Writes a line on stderr. */
  readonly err: (line: string) => void;
}

/** What is measured: the box benchmarks, the mixing benchmarks, the whole-patch benchmarks, and the sizes of the plans built. */
export interface Suite {
  /** The box benchmarks. */
  readonly boxes: readonly BoxBenchmark[];
  /** The mixing benchmarks. */
  readonly mixes: readonly MixBenchmark[];
  /** The whole-patch benchmarks. */
  readonly patches: readonly PatchBenchmark[];
  /** The plan sizes, in oscillators, increasing. */
  readonly sizes: readonly number[];
}

/** The benchmarks `check` and `bless` run. */
export const SUITE: Suite = { boxes: BOX_BENCHMARKS, mixes: MIX_BENCHMARKS, patches: PATCH_BENCHMARKS, sizes: PLAN_SIZES };

/** The baseline, from the repository root. */
export const BASELINE_FILE = "spec/benchmark-baseline.json";

/** The thresholds, from the repository root. */
export const THRESHOLDS_FILE = "spec/benchmark-thresholds.json";

/** The engine module measured, from the repository root (the package script {@link BUILD_SCRIPT} writes it). */
export const MODULE_FILE = "bindings/audio-wasm/dist/engine.wasm";

/** The script of this package that builds {@link MODULE_FILE}, named when it cannot be read. */
export const BUILD_SCRIPT = "build:wasm";

/** This command as it runs from any directory of the workspace, as its usage and hints name it. */
const COMMAND = filteredCommand(PACKAGE_NAME, "exec node scripts/benchmarks.ts");

/** The usage, printed by `help` only. */
export const USAGE = `usage: ${COMMAND} <check|bless|profile <benchmark>|help>
  check   count the instructions of every benchmark on ${MODULE_FILE}, and its size: fails on a count
          beyond the tolerance of ${THRESHOLDS_FILE} from ${BASELINE_FILE},
          either way, on a benchmark missing from either, or on plans growing faster than n log n
  bless   rewrite ${BASELINE_FILE} from the counts: run only by cargo xtask bless-benchmarks,
          after its preflight; run that instead
  profile count <benchmark>, named as check prints it ("playing an empty patch at 48 kHz in binary64"),
          on ${MODULE_FILE} once per function, that function alone counted, and print each
          function's own share, the largest first; for a box or a mix, each function's share of the
          patch holding it minus its share of the patch without it
  help    show this help`;

/**
 * Fails the command with one line: `what`, then the words of `cause` (which keep what the
 * callee said; the line is all the command reports).
 */
function failed(what: string, cause: unknown): never {
  throw new Error(`${what}: ${words(cause)}`);
}

/** The words of what was thrown: an error's message, or the thrown value as text. */
function words(thrown: unknown): string {
  return thrown instanceof Error ? thrown.message : String(thrown);
}

/** Reads a file of the repository as text, naming it when it cannot. */
function readText(io: BenchIo, file: string): string {
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(io.read(`${io.repository}/${file}`));
  } catch (error) {
    failed(`cannot read ${file}`, error);
  }
}

/** Runs `parse` on the text of `file`, naming the file when it is malformed. */
function parsed<T>(io: BenchIo, file: string, parse: (text: string) => T): T {
  const text = readText(io, file);
  try {
    return parse(text);
  } catch (error) {
    failed(file, error);
  }
}

/** The built engine module's bytes. */
function builtModule(io: BenchIo): Uint8Array {
  try {
    return io.read(`${io.repository}/${MODULE_FILE}`);
  } catch (error) {
    failed(`cannot read ${MODULE_FILE} (build it (see: ${filteredCommand(PACKAGE_NAME, BUILD_SCRIPT)}))`, error);
  }
}

/** Measures `suite` on the built engine module. */
function measured(io: BenchIo, suite: Suite): Counts {
  const wasm = builtModule(io);
  try {
    return measure(countedEngine(wasm), suite.boxes, suite.mixes, suite.patches, suite.sizes);
  } catch (error) {
    failed(MODULE_FILE, error);
  }
}

/** Prints every count, one per line. */
function report(io: BenchIo, counts: Counts): void {
  for (const entry of counts.boxes) {
    io.out(`${boxName(entry)}: ${String(entry.instructions)} instructions`);
  }
  for (const entry of counts.mixes) {
    io.out(`${mixName(entry)}: ${String(entry.instructions)} instructions`);
  }
  for (const entry of counts.patches) {
    io.out(`${patchName(entry)}: ${String(entry.instructions)} instructions`);
  }
  for (const entry of counts.plans) {
    io.out(`${planName(entry.oscillators)}: ${String(entry.instructions)} instructions`);
  }
  io.out(`${MODULE_NAME}: ${String(counts.moduleBytes)} bytes`);
}

/** Prints `problems` on stdout and one `error:` line about `what`; returns the exit code. */
function verdict(io: BenchIo, problems: readonly string[], what: string): number {
  if (problems.length === 0) {
    return 0;
  }
  for (const problem of problems) {
    io.out(oneLine(problem));
  }
  io.err(boundedLine("error: ", what, ` (${String(problems.length)} problem(s); see spec/benchmarks.md)`));
  return 1;
}

/** `check`: compares the counts with the baseline and the law. */
function check(io: BenchIo, suite: Suite): number {
  const thresholds = parsed(io, THRESHOLDS_FILE, parseThresholds);
  const baseline = parsed(io, BASELINE_FILE, parseBaseline);
  const counts = measured(io, suite);
  report(io, counts);
  return verdict(io, [...regressions(counts, baseline, thresholds.tolerancePercent), ...nLogNProblems(counts.plans)], `the benchmarks of ${MODULE_FILE} moved beyond the thresholds of ${THRESHOLDS_FILE} from ${BASELINE_FILE}`);
}

/** `bless`: rewrites the baseline, unless the plans break the n log n law. */
function bless(io: BenchIo, suite: Suite): number {
  const counts = measured(io, suite);
  report(io, counts);
  const status = verdict(io, nLogNProblems(counts.plans), `no ${BASELINE_FILE} written: the plans of ${MODULE_FILE} break the n log n law`);
  if (status !== 0) {
    return status;
  }
  try {
    io.write(`${io.repository}/${BASELINE_FILE}`, formatBaseline(counts));
  } catch (error) {
    failed(`cannot write ${BASELINE_FILE}`, error);
  }
  io.out(`wrote ${BASELINE_FILE}`);
  return 0;
}

/** One function's share of a profiled count: what it counts, minus what it subtracts. */
interface Share {
  /** The function. */
  readonly index: number;
  /** Its name, if the module names it. */
  readonly name: string | undefined;
  /** Its instructions in the run counted. */
  readonly counted: bigint;
  /** Its instructions in the run subtracted, undefined when the benchmark subtracts none. */
  readonly subtracted: bigint | undefined;
}

/** The share of each function that ran in `counted` or `subtracted`. */
function shares(counted: Profile, subtracted: Profile | undefined): Share[] {
  if (subtracted === undefined) {
    return counted.functions.map((entry) => ({ index: entry.index, name: entry.name, counted: entry.instructions, subtracted: undefined }));
  }
  const byIndex = (found: Profile): Map<number, FunctionCount> => new Map(found.functions.map((entry) => [entry.index, entry]));
  const [more, less] = [byIndex(counted), byIndex(subtracted)];
  // Every function that ran in either, each once, named by the entry of either.
  return [...new Map([...less, ...more]).values()].map((entry) => ({
    index: entry.index,
    name: entry.name,
    counted: more.get(entry.index)?.instructions ?? 0n,
    subtracted: less.get(entry.index)?.instructions ?? 0n,
  }));
}

/** The difference of a share, its whole count when nothing is subtracted. */
function net(share: Share): bigint {
  return share.counted - (share.subtracted ?? 0n);
}

/** The square of a share's difference: larger as the difference is larger, whatever its sign. */
function squared(share: Share): bigint {
  const value = net(share);
  return value * value;
}

/** The order of the shares printed: the largest difference first, whatever its sign, ties by function index. */
function byShare(first: Share, second: Share): number {
  const larger = Number(squared(second) - squared(first));
  return larger === 0 ? first.index - second.index : larger;
}

/** `profile`: the count of the benchmark `name`, split by function. */
function profiled(io: BenchIo, suite: Suite, name: string, profiler: Profiler): number {
  const runs = runsOf(name, suite.boxes, suite.mixes, suite.patches, suite.sizes);
  if (runs === undefined) {
    io.err(boundedLine("error: ", `no benchmark is named "${name}"`, `: name one as check prints it (see: ${COMMAND} help)`));
    return 2;
  }
  const wasm = builtModule(io);
  const of = (run: Run): Profile => {
    try {
      return profiler(wasm, (instrumented) => run(new WebAssembly.Module(instrumented)));
    } catch (error) {
      failed(`${MODULE_FILE}, profiling ${name}`, error);
    }
  };
  const counted = of(runs.counted);
  const subtracted = runs.subtracted === undefined ? undefined : of(runs.subtracted);
  const found = shares(counted, subtracted)
    .filter((share) => net(share) !== 0n)
    .sort(byShare);
  const total = counted.total - (subtracted?.total ?? 0n);
  io.out(oneLine(`${name}: ${String(total)} instructions${subtracted === undefined ? "" : ` (${String(counted.total)} - ${String(subtracted.total)})`}, by function, each its own instructions, its callees' apart:`));
  for (const share of found) {
    const parts = share.subtracted === undefined ? "" : ` (${String(share.counted)} - ${String(share.subtracted)})`;
    io.out(oneLine(`${String(net(share))}${parts} function ${String(share.index)} ${share.name ?? "(unnamed)"}`));
  }
  return 0;
}

/**
 * The command: runs `args` (the program name excluded) and returns the exit code, as every
 * command-line tool of the repository does: 0 on success, 1 when the work failed (one
 * `error:` line on stderr, the problems on stdout), 2 for a usage error.
 */
export function benchMain(io: BenchIo, args: readonly string[], suite: Suite = SUITE, profiler: Profiler = profile): number {
  const [command, ...rest] = args;
  if (command === "profile") {
    const [name, ...more] = rest;
    if (name === undefined || more.length > 0) {
      io.err(`error: \`profile\` takes one benchmark's name (see: ${COMMAND} help)`);
      return 2;
    }
    try {
      return profiled(io, suite, name, profiler);
    } catch (error) {
      io.err(boundedLine("error: ", words(error), ""));
      return 1;
    }
  }
  if (command !== "check" && command !== "bless" && command !== "help") {
    io.err(boundedLine("error: ", command === undefined ? "no command given" : `unknown command "${command}"`, ` (see: ${COMMAND} help)`));
    return 2;
  }
  if (rest.length > 0) {
    io.err(`error: \`${command}\` takes no argument (see: ${COMMAND} help)`);
    return 2;
  }
  try {
    switch (command) {
      case "help":
        io.out(USAGE);
        return 0;
      case "check":
        return check(io, suite);
      case "bless":
        return bless(io, suite);
    }
  } catch (error) {
    io.err(boundedLine("error: ", words(error), ""));
    return 1;
  }
}
