import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { manifestScripts } from "@poyetik/config/manifest";
import { describe, expect, test } from "vitest";
import { BASELINE_FILE, benchMain, BUILD_SCRIPT, MODULE_FILE, SUITE, THRESHOLDS_FILE, USAGE, type BenchIo, type Profiler, type Suite } from "../../benchmarks/cli.ts";
import type { Profile } from "@poyetik/wasm-build/profile";
import { BOX_BENCHMARKS, MIX_BENCHMARKS, PATCH_BENCHMARKS, PLAN_SIZES } from "../../benchmarks/suite.ts";
import { rethrow, wasmBytes } from "../fixtures.ts";
import { assemble } from "@poyetik/wasm-build/testing/assemble";

/** The thresholds of the tests: a tolerance of 2%. */
const THRESHOLDS = JSON.stringify({
  tolerance_percent: 2,
  construction: { runs: 1, margin: 1, measured_on: "now", measured_max_ms: { chromium: 1, firefox: 1, webkit: 1 } },
  boxes: { blocks: 2, runs: 1, margin: 1, measured_on: "now", measured_max_ms: { chromium: 1, firefox: 1, webkit: 1 } },
});

/** A small suite: one box benchmark, one mixing benchmark, one whole-patch benchmark, two plans. */
const SMALL: Suite = { boxes: BOX_BENCHMARKS.slice(0, 1), mixes: MIX_BENCHMARKS.slice(0, 1), patches: PATCH_BENCHMARKS.slice(0, 1), sizes: [3, 5] };

/** A fake outside world over files in memory, recording what is printed and written. */
class Fake implements BenchIo {
  /** The repository root. */
  readonly repository = "/repo";
  /** The files by path: bytes, or what reading them throws. */
  readonly files = new Map<string, Uint8Array | Error | string>();
  /** The lines printed on stdout. */
  readonly printed: string[] = [];
  /** The lines printed on stderr. */
  readonly errors: string[] = [];
  /** What is thrown on a write, if anything. */
  writeFails: unknown;

  /**
   * Starts with the thresholds and the built module.
   * @param baseline The baseline file, if any.
   */
  constructor(baseline?: string) {
    this.files.set(`/repo/${THRESHOLDS_FILE}`, new TextEncoder().encode(THRESHOLDS));
    this.files.set(`/repo/${MODULE_FILE}`, new Uint8Array(wasmBytes()));
    if (baseline !== undefined) {
      this.files.set(`/repo/${BASELINE_FILE}`, new TextEncoder().encode(baseline));
    }
  }

  /** Reads a file of {@link Fake.files}. */
  readonly read = (path: string): Uint8Array => {
    const file = this.files.get(path);
    if (file === undefined) {
      throw new Error(`ENOENT: ${path}`);
    }
    if (file instanceof Error) {
      throw file;
    }
    if (typeof file === "string") {
      rethrow(file);
    }
    return file;
  };

  /** Writes a file of {@link Fake.files}, unless {@link Fake.writeFails}. */
  readonly write = (path: string, text: string): void => {
    if (this.writeFails !== undefined) {
      rethrow(this.writeFails);
    }
    this.files.set(path, new TextEncoder().encode(text));
  };

  /** Records a line printed on stdout. */
  readonly out = (line: string): void => {
    this.printed.push(line);
  };

  /** Records a line printed on stderr. */
  readonly err = (line: string): void => {
    this.errors.push(line);
  };

  /** A file written, as text. */
  text(path: string): string {
    const file = this.files.get(path);
    return file instanceof Uint8Array ? new TextDecoder().decode(file) : "";
  }
}

/** Blesses a fresh fake with `suite`, and returns it. */
function blessed(suite: Suite = SMALL): Fake {
  const fake = new Fake();
  expect(benchMain(fake, ["bless"], suite)).toBe(0);
  return fake;
}

describe("benchMain", () => {
  test("blesses a baseline of every count, then checks it", () => {
    const fake = blessed();
    expect(fake.errors).toStrictEqual([]);
    expect(fake.printed).toHaveLength(10);
    expect(fake.printed[0]).toMatch(/^osc~ 440 Hz at 48 kHz in binary64: \d+ instructions$/);
    expect(fake.printed[1]).toMatch(/^osc~ 440 Hz at 48 kHz in binary32: \d+ instructions$/);
    expect(fake.printed.slice(2, 8).map((line) => line.replace(/\d+ instructions/, "N"))).toStrictEqual([
      "mixing 2 cables into one inlet at 48 kHz in binary64: N",
      "mixing 2 cables into one inlet at 48 kHz in binary32: N",
      "playing an empty patch at 48 kHz in binary64: N",
      "playing an empty patch at 48 kHz in binary32: N",
      "loading a plan of 3 oscillators: N",
      "loading a plan of 5 oscillators: N",
    ]);
    expect(fake.printed[8]).toBe(`engine module: ${String(wasmBytes().byteLength)} bytes`);
    expect(fake.printed[9]).toBe("wrote spec/benchmark-baseline.json");
    const baseline: unknown = JSON.parse(fake.text(`/repo/${BASELINE_FILE}`));
    expect(Reflect.get(Object(baseline), "mixes")).toHaveLength(2);
    expect(Reflect.get(Object(baseline), "patches")).toHaveLength(2);
    expect(Reflect.get(Object(baseline), "plans")).toHaveLength(2);
    fake.printed.length = 0;
    expect(benchMain(fake, ["check"], SMALL)).toBe(0);
    expect(fake.printed).toHaveLength(9);
    expect(fake.errors).toStrictEqual([]);
  });

  test("fails a check beyond the tolerance, naming each benchmark, with one error line", () => {
    const fake = blessed();
    const path = `/repo/${BASELINE_FILE}`;
    fake.files.set(path, new TextEncoder().encode(fake.text(path).replace(/"instructions": (\d+)/, (_all, count: string) => `"instructions": ${String(Math.round(Number(count) * 1.03))}`)));
    expect(benchMain(fake, ["check"], SMALL)).toBe(1);
    expect(fake.printed.at(-1)).toMatch(/^osc~ 440 Hz at 48 kHz in binary64: \d+ instructions, baseline \d+ \(-2\.9\d%, beyond ±2%\)$/);
    expect(fake.errors).toStrictEqual(["error: the benchmarks of bindings/audio-wasm/dist/engine.wasm moved beyond the thresholds of spec/benchmark-thresholds.json from spec/benchmark-baseline.json (1 problem(s); see spec/benchmarks.md)"]);
  });

  test("fails a check when the engine module's size moved beyond the tolerance", () => {
    const fake = blessed();
    const path = `/repo/${BASELINE_FILE}`;
    const size = wasmBytes().byteLength;
    fake.files.set(path, new TextEncoder().encode(fake.text(path).replace(`"module_bytes": ${String(size)}`, `"module_bytes": ${String(Math.round(size / 1.03))}`)));
    expect(benchMain(fake, ["check"], SMALL)).toBe(1);
    expect(fake.printed.at(-1)).toMatch(new RegExp(`^engine module: ${String(size)} bytes, baseline \\d+ \\(\\+3\\.0\\d%, beyond ±2%\\)$`));
  });

  test("fails a check, and refuses to bless, when plans break the n log n law", () => {
    const decreasing: Suite = { boxes: [], mixes: [], patches: [], sizes: [5, 3] };
    const fake = blessed({ boxes: [], mixes: [], patches: [], sizes: [3] });
    expect(benchMain(fake, ["check"], decreasing)).toBe(1);
    expect(fake.printed.filter((line) => line === "the n log n law needs plans in increasing size: 3 oscillators after 5")).toHaveLength(1);
    expect(fake.errors).toStrictEqual(["error: the benchmarks of bindings/audio-wasm/dist/engine.wasm moved beyond the thresholds of spec/benchmark-thresholds.json from spec/benchmark-baseline.json (2 problem(s); see spec/benchmarks.md)"]);
    const before = fake.text(`/repo/${BASELINE_FILE}`);
    fake.errors.length = 0;
    expect(benchMain(fake, ["bless"], decreasing)).toBe(1);
    expect(fake.errors).toStrictEqual(["error: no spec/benchmark-baseline.json written: the plans of bindings/audio-wasm/dist/engine.wasm break the n log n law (1 problem(s); see spec/benchmarks.md)"]);
    expect(fake.text(`/repo/${BASELINE_FILE}`)).toBe(before);
  });

  test("names the file it cannot read, or whose contents are wrong", () => {
    const missing = new Fake();
    expect(benchMain(missing, ["check"], SMALL)).toBe(1);
    expect(missing.errors).toStrictEqual(["error: cannot read spec/benchmark-baseline.json: ENOENT: /repo/spec/benchmark-baseline.json"]);
    const malformed = new Fake("{}");
    expect(benchMain(malformed, ["check"], SMALL)).toBe(1);
    expect(malformed.errors).toStrictEqual(['error: spec/benchmark-baseline.json: expected {"boxes": [...], "mixes": [...], "patches": [...], "plans": [...], "module_bytes": <whole>}']);
    const thresholds = new Fake("{}");
    thresholds.files.set(`/repo/${THRESHOLDS_FILE}`, Uint8Array.of(0xff));
    expect(benchMain(thresholds, ["check"], SMALL)).toBe(1);
    expect(thresholds.errors[0]).toMatch(/^error: cannot read spec\/benchmark-thresholds\.json: .+/);
    const noModule = new Fake();
    noModule.files.delete(`/repo/${MODULE_FILE}`);
    expect(benchMain(noModule, ["bless"], SMALL)).toBe(1);
    expect(noModule.errors).toStrictEqual(["error: cannot read bindings/audio-wasm/dist/engine.wasm (build it (see: pnpm --filter @poyetik/audio-wasm build:wasm)): ENOENT: /repo/bindings/audio-wasm/dist/engine.wasm"]);
  });

  test("names the module when it cannot be instrumented, compiled or driven, or a box costs less than nothing", () => {
    const run = (module: Uint8Array, suite: Suite = SMALL): string[] => {
      const fake = new Fake();
      fake.files.set(`/repo/${MODULE_FILE}`, module);
      expect(benchMain(fake, ["bless"], suite)).toBe(1);
      return fake.errors;
    };
    expect(run(Uint8Array.of(1, 2, 3))).toStrictEqual(["error: bindings/audio-wasm/dist/engine.wasm: not a WebAssembly module of version 1"]);
    const invalid = assemble({ functions: [{ params: 0, result: false, locals: [0x00], code: [0x6a, 0x0b], exported: "f" }] });
    expect(run(invalid)[0]).toMatch(/^error: bindings\/audio-wasm\/dist\/engine\.wasm: WebAssembly\.Module\(\): .+/);
    const empty = assemble({ functions: [{ params: 0, result: false, locals: [0x00], code: [0x0b], exported: "f" }] });
    expect(run(empty)).toStrictEqual(['error: bindings/audio-wasm/dist/engine.wasm: osc~ 440 Hz at 48 kHz in binary64: not an engine module: no memory']);
    const [first] = BOX_BENCHMARKS;
    if (first === undefined) {
      throw new Error("no benchmark");
    }
    expect(run(new Uint8Array(wasmBytes()), { boxes: [{ ...first, patch: first.without, without: first.patch }], mixes: [], patches: [], sizes: [] })[0]).toMatch(
      /^error: bindings\/audio-wasm\/dist\/engine\.wasm: osc~ 440 Hz at 48 kHz in binary64: the patch without it costs \d+ instructions more than the patch holding it$/,
    );
  });

  test("names the baseline when it cannot write it, whatever was thrown", () => {
    for (const [thrown, words] of [
      [new Error("EACCES"), "EACCES"],
      ["read-only", "read-only"],
    ] as const) {
      const fake = new Fake();
      fake.writeFails = thrown;
      expect(benchMain(fake, ["bless"], SMALL)).toBe(1);
      expect(fake.errors).toStrictEqual([`error: cannot write spec/benchmark-baseline.json: ${words}`]);
    }
  });

  test("tells a thrown value that is not an error in words", () => {
    const fake = new Fake("{}");
    fake.files.set(`/repo/${THRESHOLDS_FILE}`, "busy");
    expect(benchMain(fake, ["check"], SMALL)).toBe(1);
    expect(fake.errors).toStrictEqual(["error: cannot read spec/benchmark-thresholds.json: busy"]);
  });

  test("prints its usage on help only, and refuses usage errors in one line", () => {
    const help = new Fake();
    expect(benchMain(help, ["help"])).toBe(0);
    expect([help.printed, help.errors]).toStrictEqual([[USAGE], []]);
    expect(USAGE.split("\n")[0]).toBe("usage: pnpm --filter @poyetik/audio-wasm exec node scripts/benchmarks.ts <check|bless|profile <benchmark>|help>");
    for (const [args, reason] of [
      [[], "no command given"],
      [["nope"], 'unknown command "nope"'],
      [["nope", "x"], 'unknown command "nope"'],
      [["check", "x"], "`check` takes no argument"],
      [["bless", "x"], "`bless` takes no argument"],
      [["help", "x"], "`help` takes no argument"],
      [["\u001b[2Jx"], 'unknown command "\\u{1b}[2Jx"'],
    ] as const) {
      const fake = new Fake();
      expect(benchMain(fake, args)).toBe(2);
      expect([fake.printed, fake.errors]).toStrictEqual([[], [`error: ${reason} (see: pnpm --filter @poyetik/audio-wasm exec node scripts/benchmarks.ts help)`]]);
    }
  });

  test("names, in a usage error, a command that runs as written in the package and prints the usage", () => {
    const fake = new Fake();
    expect(benchMain(fake, [])).toBe(2);
    const hint = /\(see: (.+)\)$/.exec(fake.errors[0] ?? "")?.[1];
    expect(hint).toBeDefined();
    const [program = "", ...args] = (hint ?? "").split(" ");
    const ran = spawnSync(program, args, { cwd: fileURLToPath(new URL("../..", import.meta.url)), encoding: "utf8" });
    expect([ran.status, ran.stdout, ran.stderr]).toStrictEqual([0, `${USAGE}\n`, ""]);
  });

  test("escapes what it prints of a problem", () => {
    const [first] = BOX_BENCHMARKS;
    if (first === undefined) {
      throw new Error("no benchmark");
    }
    const fake = blessed({ boxes: [{ ...first, setting: "a\nb" }], mixes: [], patches: [], sizes: [] });
    expect(benchMain(fake, ["check"], SMALL)).toBe(1);
    expect(fake.printed).toContain("osc~ a\\u{a}b in binary64: in the baseline, measured by no benchmark");
    expect(fake.printed).toContain("osc~ a\\u{a}b in binary32: in the baseline, measured by no benchmark");
  });

  test("runs the whole suite by default, as the paths of the repository say", () => {
    expect(SUITE).toStrictEqual({ boxes: BOX_BENCHMARKS, mixes: MIX_BENCHMARKS, patches: PATCH_BENCHMARKS, sizes: PLAN_SIZES });
    expect([BASELINE_FILE, THRESHOLDS_FILE, MODULE_FILE]).toStrictEqual(["spec/benchmark-baseline.json", "spec/benchmark-thresholds.json", "bindings/audio-wasm/dist/engine.wasm"]);
    expect(manifestScripts(new URL("../../", import.meta.url))["benchmarks:check"]).toMatch(/^[a-z]+ scripts\/benchmarks\.ts check$/);
  });

  test("names, when the module is missing, the package script that writes it", () => {
    // The hint is followed by construction, not run (it builds the engine with cargo): the
    // script exists, runs the build command, and that command writes dist/engine.wasm of
    // this package (tested in `@poyetik/wasm-build`, its test/build-scripts.test.ts), which is MODULE_FILE.
    expect(BUILD_SCRIPT).toBe("build:wasm");
    expect(manifestScripts(new URL("../../", import.meta.url))["build:wasm"]).toMatch(/^[a-z]+ scripts\/build-wasm\.ts$/);
    expect(readFileSync(new URL("../../scripts/build-wasm.ts", import.meta.url), "utf8")).toContain('buildMain(PROCESS_IO, process.argv.slice(2), fileURLToPath(new URL("../dist/", import.meta.url)), ENGINE_MODULES, PACKAGE_NAME)');
    expect(MODULE_FILE).toBe("bindings/audio-wasm/dist/engine.wasm");
  });
});

describe("profile", () => {
  /** The help command, as a usage error names it. */
  const HELP = "(see: pnpm --filter @poyetik/audio-wasm exec node scripts/benchmarks.ts help)";
  /** A profiler that gives `profiles` in turn, recording the modules it is given, and calling no work. */
  function giving(...profiles: readonly Profile[]): { readonly profiler: Profiler; readonly modules: Uint8Array[] } {
    const modules: Uint8Array[] = [];
    let next = 0;
    return {
      modules,
      profiler: (module) => {
        modules.push(module);
        const found = profiles[next];
        next += 1;
        if (found === undefined) {
          throw new Error("profiled once too often");
        }
        return found;
      },
    };
  }
  test("splits a box's count by function: each function's share of the patch holding it minus its share of the patch without it, the largest first whatever its sign, ties by index, the equal shares left out", () => {
    const fake = new Fake();
    const { profiler, modules } = giving(
      {
        total: 100n,
        functions: [
          { index: 7, name: "_RNvCs_process", instructions: 60n },
          { index: 2, name: "render", instructions: 30n },
          { index: 3, name: undefined, instructions: 6n },
          { index: 9, name: "same", instructions: 4n },
        ],
      },
      {
        total: 70n,
        functions: [
          { index: 2, name: "render", instructions: 40n },
          { index: 9, name: "same", instructions: 4n },
          { index: 1, name: "gone", instructions: 26n },
        ],
      },
    );
    expect(benchMain(fake, ["profile", "dac~ two inlets fed at 48 kHz in binary32"], SUITE, profiler)).toBe(0);
    expect([fake.printed, fake.errors]).toStrictEqual([
      [
        "dac~ two inlets fed at 48 kHz in binary32: 30 instructions (100 - 70), by function, each its own instructions, its callees' apart:",
        "60 (60 - 0) function 7 _RNvCs_process",
        "-26 (0 - 26) function 1 gone",
        "-10 (30 - 40) function 2 render",
        "6 (6 - 0) function 3 (unnamed)",
      ],
      [],
    ]);
    expect(modules).toStrictEqual([new Uint8Array(wasmBytes()), new Uint8Array(wasmBytes())]);
  });
  test("splits a whole patch's or a plan's count by function, one profile each, ties by index", () => {
    for (const name of ["playing an empty patch at 48 kHz in binary64", "loading a plan of 5 oscillators"]) {
      const fake = new Fake();
      const { profiler, modules } = giving({
        total: 12n,
        functions: [
          { index: 4, name: "b", instructions: 5n },
          { index: 1, name: "a", instructions: 5n },
          { index: 0, name: "c", instructions: 2n },
        ],
      });
      expect(benchMain(fake, ["profile", name], SMALL, profiler), name).toBe(0);
      expect(fake.printed, name).toStrictEqual([`${name}: 12 instructions, by function, each its own instructions, its callees' apart:`, "5 function 1 a", "5 function 4 b", "2 function 0 c"]);
      expect(modules, name).toHaveLength(1);
    }
  });
  // One instrumentation and compilation of the engine module per function (485 on 2026-12-07, about 13 s on the
  // maintainer's Mac, crates/xtask/README.md): the harness's limit of 5 s would end it, not its own failure.
  test("profiles the built module with the instructions of the benchmark's own run, its functions summing to its count", { timeout: 300_000 }, () => {
    const fake = new Fake();
    const name = "playing an empty patch at 48 kHz in binary32";
    expect(benchMain(fake, ["profile", name], SMALL)).toBe(0);
    const checked = new Fake();
    expect(benchMain(checked, ["bless"], { ...SMALL, boxes: [], mixes: [], sizes: [] })).toBe(0);
    const count = checked.printed.find((line) => line.startsWith(`${name}: `))?.replace(/^.*: (\d+) instructions$/, "$1");
    expect(fake.printed[0]).toBe(`${name}: ${count ?? "none"} instructions, by function, each its own instructions, its callees' apart:`);
    const shares = fake.printed.slice(1).map((line) => /^(\d+) function (\d+) (\S+)$/.exec(line));
    expect(shares.filter((share) => share === null)).toStrictEqual([]);
    expect(String(shares.reduce((sum, share) => sum + BigInt(share?.[1] ?? "0"), 0n))).toBe(count);
    expect(fake.printed.some((line) => line.endsWith(" engine_process"))).toBe(true);
  });
  test("escapes what it prints of a function's name", () => {
    const fake = new Fake();
    const { profiler } = giving({ total: 1n, functions: [{ index: 0, name: "a\u001b[2Jb", instructions: 1n }] });
    expect(benchMain(fake, ["profile", "loading a plan of 3 oscillators"], SMALL, profiler)).toBe(0);
    expect(fake.printed[1]).toBe("1 function 0 a\\u{1b}[2Jb");
  });
  test("refuses, exit 2, a name no benchmark has, escaped, or no name, or two, naming the help", () => {
    const fake = new Fake();
    const { profiler, modules } = giving();
    expect(benchMain(fake, ["profile", "engine module"], SMALL, profiler)).toBe(2);
    expect(benchMain(fake, ["profile", "x\u001b"], SMALL, profiler)).toBe(2);
    expect(benchMain(fake, ["profile"], SMALL, profiler)).toBe(2);
    expect(benchMain(fake, ["profile", "loading a plan of 3 oscillators", "x"], SMALL, profiler)).toBe(2);
    expect([fake.printed, fake.errors, modules]).toStrictEqual([
      [],
      [
        `error: no benchmark is named "engine module": name one as check prints it ${HELP}`,
        `error: no benchmark is named "x\\u{1b}": name one as check prints it ${HELP}`,
        `error: \`profile\` takes one benchmark's name ${HELP}`,
        `error: \`profile\` takes one benchmark's name ${HELP}`,
      ],
      [],
    ]);
  });
  test("fails, exit 1, naming the module and the benchmark, when the profile fails, or the module when it cannot be read", () => {
    const fake = new Fake();
    expect(
      benchMain(fake, ["profile", "loading a plan of 3 oscillators"], SMALL, () => {
        throw new Error("the counts differ");
      }),
    ).toBe(1);
    fake.files.delete(`/repo/${MODULE_FILE}`);
    const { profiler } = giving();
    expect(benchMain(fake, ["profile", "loading a plan of 3 oscillators"], SMALL, profiler)).toBe(1);
    expect([fake.printed, fake.errors]).toStrictEqual([
      [],
      [
        `error: ${MODULE_FILE}, profiling loading a plan of 3 oscillators: the counts differ`,
        `error: cannot read ${MODULE_FILE} (build it (see: pnpm --filter @poyetik/audio-wasm ${BUILD_SCRIPT})): ENOENT: /repo/${MODULE_FILE}`,
      ],
    ]);
  });
});
