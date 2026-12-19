// The hint of `@poyetik/config`'s collection counter, run as a user would. It lives here, in
// the playground's unit tests, because the playground's setup builds both WebAssembly modules,
// which every package's allocation tests need, and because no allocation suite holds it, so
// the suites it runs never run it again.
import { spawnSync } from "node:child_process";
import { mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { stripVTControlCharacters } from "node:util";
import { collections } from "@poyetik/config/collections";
import { expect, test } from "vitest";

/** The longest the hint may run, in milliseconds: both allocation suites take about 20 s (2026-12-19). */
const LIMIT_MS = 240_000;

/** The command a refusal names, in the one form hints take. */
const HINT = /\(see: (?<command>[^)]+)\)$/u;

/**
 * The directory of each vitest run a recursive pnpm script printed, from vitest's `RUN` line,
 * read without its colors: behind pnpm's prefix (the project and the script), or bare where
 * pnpm groups each project's output instead, as it does under GitHub Actions, whose colors it
 * also forces.
 */
const RUN = /^(?:\S+ test:allocation: )? RUN {2}v\S+ (?<dir>.+)$/gmu;

test("runs the collection counter's hint from a subdirectory: the allocation tests of the audio module and the playground, passing", () => {
  // The emulation took effect: these tests run without `--expose-gc`, so the counter refuses.
  expect(typeof Reflect.get(globalThis, "gc")).toBe("undefined");
  let message = "";
  try {
    collections(() => undefined);
  } catch (error) {
    message = error instanceof Error ? error.message : String(error);
  }
  const command = HINT.exec(message)?.groups?.["command"] ?? "";
  expect(command).toBe("pnpm -r test:allocation");
  // A home of its own, where pnpm finds no user configuration, and none of the outer pnpm's
  // settings, as a user's shell would have; the repository's own configuration is read.
  const home = realpathSync(mkdtempSync(join(tmpdir(), "allocation-hint-")));
  try {
    const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !/^(npm|pnpm)_/iu.test(name) || name === "PNPM_HOME"));
    const { status, stdout, stderr } = spawnSync("sh", ["-c", command], {
      cwd: import.meta.dirname,
      env: { ...env, HOME: home, XDG_CONFIG_HOME: home },
      encoding: "utf8",
      timeout: LIMIT_MS,
    });
    const ran = [...stripVTControlCharacters(stdout).replaceAll("\r", "").matchAll(RUN)].map((match) => match.groups?.["dir"] ?? "").map((dir) => dir.split("/").slice(-2).join("/"));
    expect([status, ran.sort(), stderr]).toStrictEqual([0, ["apps/playground", "bindings/audio-wasm"], ""]);
  } finally {
    rmSync(home, { recursive: true });
  }
}, LIMIT_MS);
