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
// visual-cli is run as built: `POYETIK_VISUAL_CLI` when set, else the repository's
// `target/debug/visual-cli`, which `cargo xtask check` builds before the oracle's checks.
// `visual-cli read <file>` prints the values it holds, or refuses.
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, expect, test } from "vitest";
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

/**
 * The path of the built visual-cli: `POYETIK_VISUAL_CLI` when set, else `target/debug/visual-cli`
 * found by walking up (the tests also run from a copy of the package, deeper in the repository).
 */
function visualCli(): string {
  const given = process.env["POYETIK_VISUAL_CLI"];
  if (given !== undefined && given !== "") {
    return given;
  }
  for (let directory = new URL("./", import.meta.url); directory.pathname !== "/"; directory = new URL("../", directory)) {
    const candidate = new URL("target/debug/visual-cli", directory);
    if (existsSync(candidate)) {
      return fileURLToPath(candidate);
    }
  }
  throw new Error("no visual-cli built: run cargo build -p visual-cli, as cargo xtask check does before the oracle's checks");
}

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

/** What visual-cli reads in `content`: the line it prints, or null when it refuses it (exit 1, one error line). */
function cliReading(content: string): string | null {
  const file = join(dir, "case.json");
  writeFileSync(file, content);
  const run = spawnSync(visualCli(), ["read", file], { encoding: "utf8" });
  if (run.status === 0) {
    expect(run.stderr, content).toBe("");
    return run.stdout.replace(/\n$/u, "");
  }
  expect([run.status, run.stdout, run.stderr.split("\n").length], content).toStrictEqual([1, "", 2]);
  return null;
}

test.each(SEEDS.map((seed) => ({ seed })))("reads the texts of seed $seed as visual-cli does, accepting the same ones with the same values", ({ seed }) => {
  const random = splitMix(seed);
  let accepted = 0;
  for (let index = 0; index < TEXTS_PER_SEED; index += 1) {
    const content = text(random);
    expect(oracleReading(content), content).toBe(cliReading(content));
    accepted += oracleReading(content) === null ? 0 : 1;
  }
  // Both kinds are drawn in numbers: a test that only ever refused, or only accepted, would compare little.
  expect(accepted).toBeGreaterThan(TEXTS_PER_SEED / 20);
  expect(accepted).toBeLessThan(TEXTS_PER_SEED - TEXTS_PER_SEED / 20);
});
