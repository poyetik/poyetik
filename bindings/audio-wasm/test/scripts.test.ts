// The command-line contract of this package's build and benchmark commands, on their real
// entry points run as processes: one `error:` line on stderr, exit 1 for a failure, 2 for a
// usage error, and a closed stdout never an error. Only the paths that stop before cargo
// runs are taken, so that no build starts; each process is bounded in time, since a
// synchronous spawn cannot be interrupted by the test's own timeout.
import { scriptsOf } from "@poyetik/wasm-build/testing/scripts";
import { expect, test } from "vitest";
import { PACKAGE_NAME } from "../scripts/module.ts";

/** This package's scripts. */
const { run, runClosed, runHint } = scriptsOf(new URL("../", import.meta.url));

test("refuses an argument to any command with a usage error and exit code 2", () => {
  expect(run("build-wasm.ts", ["--help"], {})).toStrictEqual({ status: 2, stdout: "", stderr: 'error: build:wasm takes no argument but help or one of engine-64.wasm, engine-16.wasm, engine-32.wasm, engine-128.wasm, engine-256.wasm, engine-512.wasm, engine-1024.wasm, --default, not "--help" (see: pnpm --filter @poyetik/audio-wasm build:wasm help)\n' });
  expect(run("reproducible.ts", ["now"], {})).toStrictEqual({ status: 2, stdout: "", stderr: 'error: test:reproducible takes no argument but help, not "now" (see: pnpm --filter @poyetik/audio-wasm test:reproducible help)\n' });
  expect(run("ir.ts", ["later"], {})).toStrictEqual({ status: 2, stdout: "", stderr: 'error: test:ir takes no argument but help, not "later" (see: pnpm --filter @poyetik/audio-wasm test:ir help)\n' });
  expect(run("ir.ts", ["help"], {})).toMatchObject({ status: 0, stderr: "" });
  expect(run("build-wasm.ts", ["help"], {})).toMatchObject({ status: 0, stderr: "" });
  expect(run("benchmarks.ts", ["now"], {})).toStrictEqual({ status: 2, stdout: "", stderr: 'error: unknown command "now" (see: pnpm --filter @poyetik/audio-wasm exec node scripts/benchmarks.ts help)\n' });
  expect(run("benchmarks.ts", ["help"], {})).toMatchObject({ status: 0, stderr: "" });
});

test("explains a failure in one line and exit code 1, never a stack trace", () => {
  expect(run("reproducible.ts", [], { TMPDIR: "/nonexistent-directory-of-the-test" })).toStrictEqual({
    status: 1,
    stdout: "",
    stderr: "error: cannot create a temporary directory in /nonexistent-directory-of-the-test: ENOENT\n",
  });
  expect(run("build-wasm.ts", [], { PATH: "" })).toStrictEqual({
    status: 1,
    stdout: "",
    stderr: "error: rustc --print sysroot could not be run: Error: spawnSync rustc ENOENT\n",
  });
  expect(run("ir.ts", [], { PATH: "" })).toStrictEqual({
    status: 1,
    stdout: "",
    stderr: "error: rustc --print sysroot could not be run: Error: spawnSync rustc ENOENT\n",
  });
});

test("takes a closed stdout as no error: the exit code stays the command's", async () => {
  for (const script of ["build-wasm.ts", "reproducible.ts", "ir.ts", "benchmarks.ts"]) {
    expect(await runClosed(script, ["help"]), script).toStrictEqual({ status: 0, stderr: "" });
  }
});

test("gives hints that run as written from any directory of a workspace, printing the usage they point to", () => {
  const refusals = [
    ["build-wasm.ts", "--help"],
    ["reproducible.ts", "now"],
    ["ir.ts", "later"],
    ["benchmarks.ts", "now"],
  ] as const;
  // A package name other than its manifest's would match no package: pnpm would print no usage.
  const ran = refusals.map(([script, argument]): [string, number | null, boolean] => {
    const { stderr } = run(script, [argument], {});
    const hint = /\(see: (?<command>[^)]+)\)\n$/u.exec(stderr)?.groups?.["command"] ?? "";
    const { status, stdout } = runHint(hint);
    // The usage the hint prints (after pnpm's own lines, for a script) names the command as the
    // hint gives it, its "help" apart.
    return [hint, status, stdout.split("\n").some((line) => line.startsWith(`usage: ${hint.replace(/ help$/u, "")} `))];
  });
  expect(ran.filter(([, status, usage]) => status !== 0 || !usage)).toStrictEqual([]);
  expect(ran.map(([hint]) => hint.split(" ").slice(0, 3).join(" "))).toStrictEqual(refusals.map(() => `pnpm --filter ${PACKAGE_NAME}`));
});
