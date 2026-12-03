// The oracle reads the visual cases exactly as visual-cli does: both readers are given the
// same texts and must accept the same ones with the same values and refuse the others.
// Thousands are drawn from fixed seeds (the same texts on every run and every machine):
// valid cases, each field at and past its own bounds, numbers no field accepts, fields
// missing, unknown or written twice, and random edits of a valid text. Others are built one
// by one from a valid case: the bounds that span fields (an image's pixels, a case's
// rendered pixels), each at and one step past it, and a number in every form JSON's grammar
// allows (with or without a sign, a fraction, an exponent in e or E, signed or not) in every
// numeric field.
//
// A divergence this test ever finds is minimized and kept in the corpus both readers already
// replay on every run: `conformance/visual/cases` when both must accept it, with its
// reference, `conformance/visual/invalid/cases` when both must refuse it. So a bug found once
// never depends on a seed again.
//
// The visual-cli it runs is the one cargo builds from the current source before the tests and
// names (`cargo build --message-format=json`), copied at once into the test's own directory and
// run from there: never a binary found at a fixed path, through a variable or left on disk by an
// earlier build, and never the path cargo named, which another build into the same target
// directory (`CARGO_TARGET_DIR` shared by two checkouts) would overwrite while the tests run. So
// the reader compared is the one the sources hold; the one window left is between the build's
// end and the copy, a few milliseconds. The check builds visual-cli unoptimized in its setup,
// before the gates and this package's checks (the export itself runs an optimized build), so that
// build is already done and costs a fraction of a second.
// `visual-cli read <file>` prints the values it holds, or refuses.
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, expect, test } from "vitest";
import { MAX_IMAGE_PIXELS, MAX_RENDERED_PIXELS, parseVisualCase } from "../src/visual-inputs.ts";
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
 * The diagnostic a line of cargo's JSON messages carries, as rustc renders it, or undefined for
 * any other message: in JSON mode rustc's errors go to stdout, and stderr says only that the
 * crate did not compile, so a failed build names them from here.
 */
function renderedDiagnostic(line: string): string | undefined {
  let message: unknown;
  try {
    message = JSON.parse(line);
  } catch {
    return undefined;
  }
  const rendered = field(field(message, "message"), "rendered");
  return field(message, "reason") === "compiler-message" && typeof rendered === "string" ? rendered : undefined;
}

/**
 * The longest a build of visual-cli may take before the tests give up, in milliseconds: a hang
 * guard only, for a cold build of the crate and its dependencies, which can take minutes on one
 * core; a build already done, as the check's setup leaves it, took 0.05 to
 * 0.08 s here.
 */
const BUILD_TIMEOUT_MS = 300_000;

/** The copy, in the test's own directory, of the visual-cli cargo built, set before the tests. */
let binary = "";

beforeAll(() => {
  const build = spawnSync("cargo", ["build", "--package", "visual-cli", "--locked", "--offline", "--quiet", "--message-format=json"], {
    cwd: fileURLToPath(new URL("./", import.meta.url)),
    encoding: "utf8",
    timeout: BUILD_TIMEOUT_MS,
    killSignal: "SIGKILL",
  });
  if (build.error !== undefined || build.status !== 0) {
    const diagnostics = build.stdout.split("\n").map(renderedDiagnostic).filter((rendered) => rendered !== undefined);
    throw new Error(`cargo build --package visual-cli failed (${build.error?.message ?? `exit ${String(build.status)}`}): ${build.stderr}${diagnostics.join("")}`);
  }
  const named = build.stdout.split("\n").map(visualCliExecutable).filter((path) => path !== undefined);
  if (named.length !== 1 || named[0] === undefined) {
    throw new Error(`cargo named ${String(named.length)} visual-cli binaries, not one`);
  }
  binary = join(dir, basename(named[0]));
  copyFileSync(named[0], binary);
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
  // Written by hand rather than by JSON.stringify, which cannot write a big integer: `first` may
  // exceed 2⁵³.
  return `{"rate":${JSON.stringify(read.rate)},"width":${String(read.width)},"height":${String(read.height)},"first":${String(read.first)},"images":${String(read.images)},"square":{"side":${String(read.square.side)},"cycle":${JSON.stringify(read.square.cycle)}}}`;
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

/** The numeric places of a case, each holding 1 in the case every built text starts from. */
const PLACES = ["rate[0]", "rate[1]", "width", "height", "first", "images", "side", "cycle[0]", "cycle[1]"] as const;

/** A numeric place of a case. */
type Place = (typeof PLACES)[number];

/** The text of a case whose every numeric place holds 1 but those `written` gives, as written there. */
function built(written: Partial<Record<Place, string>>): string {
  const at = (place: Place): string => written[place] ?? "1";
  return `{"rate": [${at("rate[0]")}, ${at("rate[1]")}], "width": ${at("width")}, "height": ${at("height")}, "first": ${at("first")}, "images": ${at("images")}, "square": {"side": ${at("side")}, "cycle": [${at("cycle[0]")}, ${at("cycle[1]")}]}}`;
}

/**
 * Every form of a JSON number on the values 0 and 1, by the grammar's optional parts: a sign, a
 * fraction, an exponent in e or E, signed or not (56 forms).
 */
const FORMS = ["", "-"].flatMap((sign) =>
  ["0", "1"].flatMap((whole) => ["", ".0"].flatMap((fraction) => ["", "e0", "E0", "e+0", "E+0", "e-0", "E-0"].map((exponent) => `${sign}${whole}${fraction}${exponent}`))),
);

/**
 * Sizes at and one step past the bounds that span fields (spec/visual-design.md): an image of at
 * most 2²⁵ pixels (`MAX_IMAGE_PIXELS`), a case of at most 2²⁸ rendered (`MAX_RENDERED_PIXELS`),
 * each with whether a reader must accept it. The steps past are the nearest reachable, found by
 * an exhaustive search over widths and heights up to 16 384 and up to 10 000 images: 2761 × 12153
 * is 2²⁵ + 1 pixels; 3226 × 8321 × 10 is 2²⁸ + 4 (2²⁸ + 1 to + 3 have no factoring into a valid
 * image); nine images of 2²⁵ are one image past 2²⁸.
 */
const JOINT_SIZES = [
  { width: 16_384, height: 2048, images: 1, accepted: true },
  { width: 2761, height: 12_153, images: 1, accepted: false },
  { width: 16_384, height: 2048, images: 8, accepted: true },
  { width: 8192, height: 4096, images: 8, accepted: true },
  { width: 3226, height: 8321, images: 10, accepted: false },
  { width: 16_384, height: 2048, images: 9, accepted: false },
] as const;

test("lays its sizes at and past the bounds that span fields, as the limits say", () => {
  expect(FORMS).toHaveLength(56);
  expect(JOINT_SIZES.map(({ width, height, images }) => [width * height - MAX_IMAGE_PIXELS, width * height * images - MAX_RENDERED_PIXELS])).toStrictEqual([
    [0, -(7 * 2 ** 25)],
    [1, 2 ** 25 + 1 - MAX_RENDERED_PIXELS],
    [0, 0],
    [0, 0],
    [3226 * 8321 - MAX_IMAGE_PIXELS, 4],
    [0, 2 ** 25],
  ]);
});

test.each(JOINT_SIZES)("reads $width × $height × $images images as visual-cli does, accepted: $accepted", ({ width, height, images, accepted }) => {
  const content = built({ width: String(width), height: String(height), images: String(images) });
  const read = oracleReading(content);
  expect(read, content).toBe(cliReading(content));
  expect(read !== null, content).toBe(accepted);
});

test.each(PLACES.map((place) => ({ place })))("reads every form of a number in $place as visual-cli does, accepting only 1 and the zero the place allows", ({ place }) => {
  // 1 is valid in every place; 0 only where a value starts at 0: the first image and the side.
  const zeroAllowed = place === "first" || place === "side";
  for (const form of FORMS) {
    const content = built({ [place]: form });
    const read = oracleReading(content);
    expect(read, content).toBe(cliReading(content));
    expect(read !== null, content).toBe(form === "1" || (form === "0" && zeroAllowed));
  }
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
  expect(visualCliExecutable(JSON.stringify({ reason: "compiler-message", target: { name: "visual-cli", kind: ["bin"] }, executable: "/x" }))).toBeUndefined();
  expect(visualCliExecutable("not json")).toBeUndefined();
  expect(visualCliExecutable("")).toBeUndefined();
});

test("names the diagnostics of a failed build from cargo's messages, and nothing else", () => {
  const said = (reason: string, rendered: unknown): string => JSON.stringify({ reason, message: { rendered } });
  expect(renderedDiagnostic(said("compiler-message", "error[E0308]: mismatched types\n"))).toBe("error[E0308]: mismatched types\n");
  expect(renderedDiagnostic(said("compiler-artifact", "error[E0308]: mismatched types\n"))).toBeUndefined();
  expect(renderedDiagnostic(said("compiler-message", null))).toBeUndefined();
  expect(renderedDiagnostic(JSON.stringify({ reason: "compiler-message" }))).toBeUndefined();
  expect(renderedDiagnostic("not json")).toBeUndefined();
});
