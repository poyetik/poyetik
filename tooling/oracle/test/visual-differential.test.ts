// The oracle reads the visual cases exactly as visual-cli does: both readers are given the
// same texts, thousands of them drawn from fixed seeds (the same texts on every run and every
// machine), and must accept the same ones with the same values and refuse the others. The
// texts mix valid cases, every field at and past its bounds, numbers written in every form
// JSON allows, fields missing, unknown or written twice, and random edits of a valid text.
//
// A divergence this test ever finds is minimized and kept in the corpus both readers already
// replay on every run: `conformance/visual/cases` when both must accept it, with its
// reference, `conformance/visual/invalid/cases` when both must refuse it. So a bug found once
// never depends on a seed again.
//
// The visual-cli it runs is the one cargo builds from the current source before the tests and
// names (`cargo build --message-format=json`): never a binary found at a fixed path, through a
// variable or left on disk by an earlier build, so that the reader compared is always the one
// the sources hold, wherever cargo builds (`CARGO_TARGET_DIR` included). When the check has
// just exported the visual corpus, that build is already done and costs a fraction of a second.
// `visual-cli read <file>` prints the values it holds, or refuses.
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, expect, test } from "vitest";
import { parseVisualCase } from "../src/visual-inputs.ts";
import { splitMix } from "./split-mix.ts";

/** The seeds of the texts: fixed, so that every run reads the same texts. */
const SEEDS = [0x5eed_0001n, 0x5eed_0002n, 0x5eed_0003n, 0x5eed_0004n];

/** The texts drawn from each seed. */
const TEXTS_PER_SEED = 500;

/** The directory the texts are written to, one file at a time, removed after the tests. */
const dir = mkdtempSync(join(tmpdir(), "oracle-differential-"));

afterAll(() => {
  rmSync(dir, { recursive: true, force: true });
});

/** Reads a field of a JSON value, or undefined when it is not an object holding it. */
function field(json: unknown, key: string): unknown {
  return typeof json === "object" && json !== null ? Reflect.get(json, key) : undefined;
}

/**
 * The executable a line of cargo's JSON messages names for visual-cli's binary, or undefined for
 * any other message: a `compiler-artifact` whose target is the `visual-cli` binary.
 */
function visualCliExecutable(line: string): string | undefined {
  let message: unknown;
  try {
    message = JSON.parse(line);
  } catch {
    return undefined;
  }
  const target = field(message, "target");
  const kinds = field(target, "kind");
  const executable = field(message, "executable");
  const ours = field(message, "reason") === "compiler-artifact" && field(target, "name") === "visual-cli" && Array.isArray(kinds) && kinds.includes("bin");
  return ours && typeof executable === "string" ? executable : undefined;
}

/**
 * The longest a build of visual-cli may take before the tests give up, in milliseconds: a hang
 * guard only, for a cold build of the crate and its dependencies, which can take minutes on one
 * core; a build already done, as the check's export leaves it, took 0.05 to 0.08 s here.
 */
const BUILD_TIMEOUT_MS = 300_000;

/** The visual-cli cargo built, set before the tests. */
let binary = "";

beforeAll(() => {
  const build = spawnSync("cargo", ["build", "--package", "visual-cli", "--locked", "--offline", "--quiet", "--message-format=json"], {
    cwd: fileURLToPath(new URL("./", import.meta.url)),
    encoding: "utf8",
    timeout: BUILD_TIMEOUT_MS,
    killSignal: "SIGKILL",
  });
  if (build.error !== undefined || build.status !== 0) {
    throw new Error(`cargo build --package visual-cli failed (${build.error?.message ?? `exit ${String(build.status)}`}): ${build.stderr}`);
  }
  const named = build.stdout.split("\n").map(visualCliExecutable).filter((path) => path !== undefined);
  if (named.length !== 1 || named[0] === undefined) {
    throw new Error(`cargo named ${String(named.length)} visual-cli binaries, not one`);
  }
  binary = named[0];
}, BUILD_TIMEOUT_MS);

/** A value drawn from `pool` by `random`. */
function pick<T>(random: () => number, pool: readonly T[]): T {
  const value = pool[Math.floor(random() * pool.length)];
  if (value === undefined) {
    throw new Error("an empty pool");
  }
  return value;
}

/** The numbers a field is given: each bound, one past it, and values no field accepts. */
const NUMBERS = ["0", "1", "2", "3", "7", "60", "1000", "1001", "1002", "4096", "16384", "16385", "65535", "65536", "65537", "10000", "10001", "4294967295", "4294967296", "-1", "-0"];

/** Numbers no field accepts, by how they are written: a fraction, an exponent, a sign, a huge one. */
const WRITTEN = ["1.0", "1e3", "1E3", "0.5", "+1", "01", "1e400", "18446744073709551615", "18446744073709551616", "9007199254740993", "\"1\"", "null", "true", "[]", "{}"];

/** A number, as a field could be written. */
function number(random: () => number): string {
  return random() < 0.85 ? pick(random, NUMBERS) : pick(random, WRITTEN);
}

/** A pair, as a rate or a cycle is written, or something else in its place. */
function pair(random: () => number, valid: readonly (readonly [string, string])[]): string {
  const draw = random();
  if (draw < 0.6) {
    const [left, right] = pick(random, valid);
    return `[${left}, ${right}]`;
  }
  if (draw < 0.9) {
    return `[${number(random)}, ${number(random)}]`;
  }
  return pick(random, ["[]", "[1]", "[1, 1, 1]", "1", "{}", "null", "[1, 2.5]"]);
}

/**
 * The fields of a case, written: each its name and a value drawn from its valid values, or,
 * with probability `edge`, from its edges (each bound and one past it, so that a bound is
 * tried one field at a time), or, with probability `odd`, something odd in its place (a value
 * of another kind or written in another form, a field missing, written twice or unknown).
 * Small probabilities draw mostly valid cases, whose values both readers must then agree on;
 * large ones, mostly refusals.
 */
function fields(random: () => number, edge: number, odd: number): string[] {
  const usual = (valid: readonly string[], edges: readonly string[]): string => {
    if (random() < odd) {
      return number(random);
    }
    return pick(random, random() < edge ? edges : valid);
  };
  const usualPair = (valid: readonly (readonly [string, string])[], edges: readonly (readonly [string, string])[]): string => {
    if (random() < odd) {
      return pair(random, valid);
    }
    const [left, right] = pick(random, random() < edge ? edges : valid);
    return `[${left}, ${right}]`;
  };
  const square = [
    `"side": ${usual(["1", "21845", "32768", "40000", "65535"], ["0", "65536", "65537"])}`,
    `"cycle": ${usualPair(
      [
        ["1", "1"],
        ["3", "2"],
        ["1001", "1000"],
      ],
      [
        ["4294967295", "4294967294"],
        ["2", "4"],
        ["0", "1"],
        ["1", "0"],
      ],
    )}`,
  ];
  const all = [
    `"rate": ${usualPair(
      [
        ["60", "1"],
        ["30000", "1001"],
        ["24000", "1001"],
        ["1", "1"],
      ],
      [
        ["1000", "1"],
        ["1001", "1"],
        ["2", "2"],
        ["0", "1"],
        ["1", "0"],
      ],
    )}`,
    `"width": ${usual(["1", "2", "17", "320"], ["0", "16384", "16385"])}`,
    `"height": ${usual(["1", "3", "9", "180"], ["0", "2048", "16384", "16385"])}`,
    `"first": ${usual(["0", "3", "9007199254740993"], ["18446744073709551614", "18446744073709551615", "18446744073709551616", "-1"])}`,
    `"images": ${usual(["1", "2", "5"], ["0", "10000", "10001"])}`,
    `"square": ${random() < odd / 3 ? pick(random, ["null", "[]", "1"]) : `{${square.filter(() => random() >= odd / 6).join(", ")}${random() < odd / 6 ? `, "colour": 1` : ""}}`}`,
  ];
  const kept = all.filter(() => random() >= odd / 6);
  if (random() < odd / 6) {
    kept.push(pick(random, all));
  }
  if (random() < odd / 6) {
    kept.push(`"extra": ${number(random)}`);
  }
  return kept;
}

/** A text drawn by `random`: half of them nearly valid cases, a field at an edge now and then, half mostly odd ones, some edited at random. */
function text(random: () => number): string {
  const [edge, odd] = random() < 0.5 ? [0.04, 0.01] : [0.3, 0.4];
  const body = `{${fields(random, edge, odd).join(random() < 0.5 ? ", " : ",\n  ")}}`;
  if (random() < 0.9) {
    return body;
  }
  // A random edit of the text: a character removed, doubled or replaced.
  const at = Math.floor(random() * body.length);
  const edit = pick(random, ["remove", "double", "replace"]);
  if (edit === "remove") {
    return body.slice(0, at) + body.slice(at + 1);
  }
  const character = edit === "double" ? body.charAt(at) : pick(random, ["0", "9", "-", ".", "e", ",", "\"", "}", "]", " ", " "]);
  return body.slice(0, at) + character + body.slice(at + (edit === "double" ? 0 : 1));
}

/** What the oracle reads in `content`: the line visual-cli prints for it, or null when it refuses it. */
function oracleReading(content: string): string | null {
  let read;
  try {
    read = parseVisualCase(content, "case");
  } catch {
    return null;
  }
  return JSON.stringify({ rate: read.rate, width: read.width, height: read.height, first: 0, images: read.images, square: { side: read.square.side, cycle: read.square.cycle } }).replace('"first":0', `"first":${String(read.first)}`);
}

/**
 * The longest one run of visual-cli may take, in milliseconds: about 3 ms each, measured at a
 * load of 12 on this machine, so a run that takes more has hung, killed rather than left to block
 * the whole check (a test's own timeout cannot interrupt a synchronous spawn).
 */
const RUN_TIMEOUT_MS = 5000;

/**
 * What visual-cli reads in `content`: the line it prints, or null when it refuses the case (exit
 * 1 and one line, `error: <file>: <why>`); a run that fails otherwise (it cannot start, it hangs,
 * it cannot read the file) fails the test, naming the binary and what it printed.
 */
function cliReading(content: string): string | null {
  const file = join(dir, "case.json");
  writeFileSync(file, content);
  const run = spawnSync(binary, ["read", file], { encoding: "utf8", timeout: RUN_TIMEOUT_MS, killSignal: "SIGKILL" });
  if (run.error !== undefined) {
    throw new Error(`${binary}: ${run.error.message}`);
  }
  const said = `${binary} on ${JSON.stringify(content)}: stderr ${JSON.stringify(run.stderr)}`;
  if (run.status === 0) {
    expect(run.stderr, said).toBe("");
    return run.stdout.replace(/\n$/u, "");
  }
  expect(run.status, said).toBe(1);
  expect(run.stdout, said).toBe("");
  expect(run.stderr.startsWith(`error: ${file}: `) && run.stderr.endsWith("\n") && run.stderr.split("\n").length === 2, said).toBe(true);
  return null;
}

/**
 * The longest the texts of one seed may take, in milliseconds: 500 runs of visual-cli took 1.45 s
 * at a load of 12 on this machine; Stryker's instrumentation of the oracle slows its share at most
 * three times, and a margin of more than ten remains.
 */
const SEED_TIMEOUT_MS = 60_000;

test.each(SEEDS.map((seed) => ({ seed })))("reads the texts of seed $seed as visual-cli does, accepting the same ones with the same values", ({ seed }) => {
  const random = splitMix(seed);
  let accepted = 0;
  for (let index = 0; index < TEXTS_PER_SEED; index += 1) {
    const content = text(random);
    const read = oracleReading(content);
    expect(read, content).toBe(cliReading(content));
    accepted += read === null ? 0 : 1;
  }
  // Both kinds are drawn in numbers: a test that only ever refused, or only accepted, would compare little.
  expect(accepted).toBeGreaterThan(TEXTS_PER_SEED / 20);
  expect(accepted).toBeLessThan(TEXTS_PER_SEED - TEXTS_PER_SEED / 20);
}, SEED_TIMEOUT_MS);

test("names visual-cli's binary from cargo's messages, and nothing else", () => {
  const artifact = (name: string, kind: string, executable: unknown): string =>
    JSON.stringify({ reason: "compiler-artifact", target: { name, kind: [kind] }, executable });
  expect(visualCliExecutable(artifact("visual-cli", "bin", "/t/debug/visual-cli"))).toBe("/t/debug/visual-cli");
  expect(visualCliExecutable(artifact("visual-cli", "lib", "/t/debug/visual-cli"))).toBeUndefined();
  expect(visualCliExecutable(artifact("audio-cli", "bin", "/t/debug/audio-cli"))).toBeUndefined();
  expect(visualCliExecutable(artifact("visual-cli", "bin", null))).toBeUndefined();
  expect(visualCliExecutable(JSON.stringify({ reason: "build-finished", success: true }))).toBeUndefined();
  expect(visualCliExecutable(JSON.stringify({ reason: "compiler-artifact", target: { name: "visual-cli", kind: "bin" }, executable: "/x" }))).toBeUndefined();
  expect(visualCliExecutable("not json")).toBeUndefined();
  expect(visualCliExecutable("")).toBeUndefined();
});
