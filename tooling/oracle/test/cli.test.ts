import { EventEmitter } from "node:events";
import { resolve } from "node:path";
import { runInNewContext } from "node:vm";
import { firstUnsafe } from "@poyetik/config/one-line";
import { describe, expect, test } from "vitest";
import { MAX_VISUAL_REFERENCES_BYTES, USAGE, guardStreams, main, readExactText, readJson, type Io } from "../src/cli.ts";
import { RENDER_FORMATS } from "../src/format.ts";
import { chosen, readVectors } from "../src/settling.ts";
import { MAX_VISUAL_CASE_BYTES, parseVisualCase } from "../src/visual-inputs.ts";
import { blessedReferences, exportedImages, imageHashOf, makeWav, once, renders, sineSamples, type Renders } from "./fixtures.ts";

/** The words of the error `call` throws, read from the runtime. */
function wordsThrown(call: () => unknown): string {
  try {
    call();
  } catch (error) {
    return String(error);
  }
  return "nothing thrown";
}

/** The message `parseVisualCase` refuses `text` with, as the visual verdict quotes it. */
function parseError(text: string, name: string): string {
  try {
    parseVisualCase(text, name);
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
  return "accepted";
}

/** Valid mono WAV files of every render format: 32 frames of a 1 kHz sine at 8 kHz, matching `CHANNEL`, and their hashes. */
const tone = once(() => renders(1, 32, 8000, 1000));
/** The reference hashes of `tone`. */
const hashes = (): Renders["hashes"] => tone().hashes;
/** The expected signal of the single channel of `tone`. */
const CHANNEL = { sine: { frequency: 1000, amplitude: 1, phase: 0 } };

/** Files in memory, and what the command printed. */
function memory(files: Record<string, string | Uint8Array>): Io & { lines: string[]; errors: string[]; limits: Map<string, number> } {
  const lines: string[] = [];
  const errors: string[] = [];
  const limits = new Map<string, number>();
  const get = (path: string): string | Uint8Array => {
    const file = files[path];
    if (file === undefined) {
      throw new Error(`ENOENT: ${path}`);
    }
    return file;
  };
  return {
    lines,
    errors,
    limits,
    readBytes: (path, limit) => {
      limits.set(path, limit);
      const file = get(path);
      const bytes = typeof file === "string" ? new TextEncoder().encode(file) : file;
      if (bytes.length > limit) {
        throw new Error(`cannot read ${path}: larger than ${String(limit)} bytes`);
      }
      return bytes;
    },
    withFile: (path, use) => {
      const file = get(path);
      const bytes = typeof file === "string" ? new TextEncoder().encode(file) : file;
      let at = 0;
      return use({
        size: bytes.length,
        read: (into) => {
          const piece = bytes.subarray(at, at + into.length);
          into.set(piece);
          at += piece.length;
          return piece.length;
        },
      });
    },
    list: (dir) =>
      Object.keys(files)
        .filter((path) => path.startsWith(`${dir}/`))
        .map((path) => path.slice(dir.length + 1)),
    out: (line) => lines.push(line),
    err: (line) => errors.push(line),
  };
}

/** A conformance directory with one case, `tone`, and its exported WAV files, one per render format. */
function corpus(references: Record<string, unknown>): Record<string, string | Uint8Array> {
  return {
    "conf/cases/tone.json": JSON.stringify({ sample_rate: 8000, frames: 32 }),
    "conf/cases/.DS_Store": "written by a file manager",
    "conf/references.json": JSON.stringify(references),
    "conf/expectations.json": JSON.stringify({ tone: { sample_rate: 8000, frames: 32, channels: [CHANNEL] } }),
    ...Object.fromEntries([...tone().wavs].map(([format, bytes]) => [`wav/tone.${format}.wav`, bytes])),
    "wav/notes.txt": "not a WAV file",
  };
}

describe("main", () => {
  test("passes a matching corpus", () => {
    const io = memory(corpus({ tone: hashes() }));
    expect(main(["conf", "wav"], io)).toBe(0);
    expect(io.lines).toHaveLength(3);
    RENDER_FORMATS.forEach((format, index) => {
      expect(io.lines[index]).toMatch(new RegExp(`^ok {7}tone ${format} `));
    });
    expect(io.errors).toStrictEqual([]);
  });

  test("fails, with the number of problems, on a mismatch", () => {
    const io = memory(corpus({ tone: { ...hashes(), binary64: "0".repeat(64) } }));
    expect(main(["conf", "wav"], io)).toBe(1);
    expect(io.lines[0]).toMatch(/^FAIL {5}tone binary64: hash: /);
    expect(io.errors).toStrictEqual(["error: oracle failed on conf against wav: 1 problem(s)"]);
  });

  test("names both directories in its summary, escaped", () => {
    const moved = Object.fromEntries(
      Object.entries(corpus({ tone: { ...hashes(), binary32: "0".repeat(64) } })).map(([path, file]) => [path.replace(/^conf\//, "con\u001b[2Jf/").replace(/^wav\//, "wa\nv/"), file]),
    );
    const io = memory(moved);
    expect(main(["con\u001b[2Jf", "wa\nv"], io)).toBe(1);
    expect(io.errors).toStrictEqual(["error: oracle failed on con\\u{1b}[2Jf against wa\\u{a}v: 1 problem(s)"]);
  });

  test("reads each file with the limit of its kind, as audio-cli does", () => {
    const io = memory(corpus({ tone: hashes() }));
    expect(main(["conf", "wav"], io)).toBe(0);
    expect(io.limits).toStrictEqual(
      new Map([
        ["conf/cases/tone.json", 65_536],
        ["conf/references.json", 1_048_576],
        ["conf/expectations.json", 1_048_576],
        ...RENDER_FORMATS.map((format) => [`wav/tone.${format}.wav`, 2 ** 32 + 7] as const),
      ]),
    );
    const large = memory({ ...corpus({ tone: hashes() }), "conf/cases/tone.json": `{"sample_rate":8000,"frames":32}${" ".repeat(65_536)}` });
    expect(main(["conf", "wav"], large)).toBe(1);
    expect(large.errors).toStrictEqual(["error: cannot read conf/cases/tone.json: larger than 65536 bytes"]);
  });

  test("fails on unreadable or invalid inputs", () => {
    const io = memory({ ...corpus({ tone: hashes() }), "conf/cases/tone.json": "{" });
    expect(main(["conf", "wav"], io)).toBe(1);
    expect(io.lines).toHaveLength(1);
    expect(io.lines[0]).toMatch(/^FAIL {5}tone: invalid conformance input: tone: not JSON \(SyntaxError: /);
    const unreadable = memory({ ...corpus({}), "conf/references.json": "{" });
    expect(main(["conf", "wav"], unreadable)).toBe(1);
    expect(unreadable.errors).toHaveLength(1);
    expect(unreadable.errors[0]).toMatch(/^error: conf\/references\.json: SyntaxError: /);
    const missing = memory({});
    expect(main(["conf", "wav"], missing)).toBe(1);
    expect(missing.errors).toStrictEqual(["error: ENOENT: conf/references.json"]);
  });

  test("refuses every file of a case folder but case files and those operating systems write, as audio-cli and visual-cli do", () => {
    // A file not read is never skipped in silence: a case saved under another extension, a
    // hidden one, a note, would otherwise leave the corpus without saying so.
    const refusal = "not a .json file (beside them, a folder of cases or patches may hold only the files operating systems write: .DS_Store, ._*, Thumbs.db and desktop.ini)";
    for (const name of ["notes.txt", "sine.JSON", "sine.json.txt", ".notes", "README", "DS_Store", ".ds_store", "thumbs.db", "Desktop.ini"]) {
      const io = memory({ ...corpus({ tone: hashes() }), [`conf/cases/${name}`]: "{}" });
      expect(main(["conf", "wav"], io)).toBe(1);
      expect(io.lines).toStrictEqual([]);
      expect(io.errors).toStrictEqual([`error: conf/cases/${name}: ${refusal}`]);
      const visual = memory({ ...visualCorpus(squareImages().hash), [`vis/cases/${name}`]: "{}" });
      expect(main(["visual", "vis", "out"], visual)).toBe(1);
      expect(visual.errors).toStrictEqual([`error: vis/cases/${name}: ${refusal}`]);
    }
    const plain = memory(corpus({ tone: hashes() }));
    const plainCode = main(["conf", "wav"], plain);
    const plainVisual = memory(visualCorpus(squareImages().hash));
    const plainVisualCode = main(["visual", "vis", "out"], plainVisual);
    for (const name of [".DS_Store", "._tone.json", "._", "Thumbs.db", "desktop.ini"]) {
      const io = memory({ ...corpus({ tone: hashes() }), [`conf/cases/${name}`]: "written by a file manager" });
      expect([main(["conf", "wav"], io), io.lines, io.errors]).toStrictEqual([plainCode, plain.lines, plain.errors]);
      const visual = memory({ ...visualCorpus(squareImages().hash), [`vis/cases/${name}`]: "written by a file manager" });
      expect([main(["visual", "vis", "out"], visual), visual.lines, visual.errors]).toStrictEqual([plainVisualCode, plainVisual.lines, plainVisual.errors]);
    }
  });

  test("reads only case names, as audio-cli does: lowercase ASCII letters, digits, dots and hyphens, starting with a letter or a digit", () => {
    for (const name of ["a", "0", "z9", "a.b-c", "sine-1.1754944e-38-at-8k", "9-.", "0.-"]) {
      const io = memory({ ...corpus({ tone: hashes() }), [`conf/cases/${name}.json`]: JSON.stringify({ sample_rate: 8000, frames: 32 }) });
      expect(main(["conf", "wav"], io)).toBe(1);
      expect(io.errors).toStrictEqual(["error: oracle failed on conf against wav: 1 problem(s)"]);
    }
    for (const name of ["A", "sinE", "my case", "-x", ".x", "a_b", "é", "a$(b)", "a\u0000", ".."]) {
      const io = memory({ ...corpus({ tone: hashes() }), [`conf/cases/${name}.json`]: "{}" });
      expect(main(["conf", "wav"], io)).toBe(1);
      expect(io.lines).toStrictEqual([]);
      expect(io.errors).toStrictEqual([
        `error: conf/cases/${name.replace("\u0000", "\\u{0}")}.json: not a case name (lowercase ASCII letters, digits, dots and hyphens, starting with a letter or a digit)`,
      ]);
    }
  });

  test("reports what is thrown even when it is not an Error of this realm", () => {
    // An Error of another realm is not an `instanceof Error` here.
    const io = { ...memory(corpus({})), list: (): readonly string[] => {
      const thrown: unknown = runInNewContext("throw new Error('no listing')");
      return [String(thrown)];
    } };
    const errors: string[] = [];
    expect(main(["conf", "wav"], { ...io, err: (line) => errors.push(line) })).toBe(1);
    expect(errors).toStrictEqual(["error: Error: no listing"]);
  });

  test("explains its arguments on stdout when asked", () => {
    expect(USAGE).toBe("usage: node src/bin.ts <conformance dir> <dir of exported WAV files>\n       node src/bin.ts visual <visual conformance dir> <dir of exported images>\n       node src/bin.ts settling-vectors <test matrix>\n       node src/bin.ts help\n(in tooling/oracle)");
    const io = memory({});
    expect(main(["help"], io)).toBe(0);
    expect(io.lines).toStrictEqual([USAGE]);
    expect(io.errors).toStrictEqual([]);
  });

  test("reads help followed by another argument as two directories", () => {
    const io = memory({});
    expect(main(["help", "wav"], io)).toBe(1);
    expect(io.errors).toStrictEqual(["error: ENOENT: help/references.json"]);
    expect(io.lines).toStrictEqual([]);
  });

  test.each([
    [[], 0],
    [["conf"], 1],
    [["conf", "wav", "extra"], 3],
  ])("rejects %o with one error line and the reason", (args, count) => {
    const io = memory({});
    expect(main(args, io)).toBe(2);
    expect(io.errors).toStrictEqual([`error: expected <conformance dir> <dir of exported WAV files>, or visual <visual conformance dir> <dir of exported images>, got ${String(count)} argument(s) (see: pnpm --filter @poyetik/oracle exec node src/bin.ts help)`]);
    expect(io.lines).toStrictEqual([]);
  });
});

/** The text of a visual case: 2 × 1 pixels, 2 images from image 3, at 60 per second, a square of half the height. */
const SQUARE_CASE = JSON.stringify({ rate: [60, 1], width: 2, height: 1, first: 3, images: 2, square: { side: 32_768, cycle: [1, 1] } });

/** The images `visual-cli export` writes for `SQUARE_CASE`, exactly, and their hash. */
const squareImages = once(() => {
  const declared = parseVisualCase(SQUARE_CASE, "square");
  const bytes = exportedImages(declared);
  return { bytes, hash: imageHashOf(declared, bytes) };
});

/** A visual conformance directory, `vis`, with the one case `square`, and its exported images in `out`. */
function visualCorpus(reference: string): Record<string, string | Uint8Array> {
  return {
    "vis/cases/square.json": SQUARE_CASE,
    "vis/cases/Thumbs.db": "written by a file manager",
    "vis/references.json": blessedReferences({ square: reference }),
    "out/square.rgba32f": squareImages().bytes,
    "out/notes.txt": "not exported images",
  };
}

describe("main, visual", () => {
  test("passes exported images that are the definition's, with their hash", () => {
    const io = memory(visualCorpus(squareImages().hash));
    expect(main(["visual", "vis", "out"], io)).toBe(0);
    expect(io.lines).toStrictEqual([`ok       square ${squareImages().hash}`]);
    expect(io.errors).toStrictEqual([]);
  });

  test("fails, with the number of problems, on a hash that is not the reference", () => {
    const io = memory(visualCorpus("0".repeat(64)));
    expect(main(["visual", "vis", "out"], io)).toBe(1);
    expect(io.lines).toStrictEqual([
      `FAIL     square.rgba32f: image hash ${squareImages().hash}, not the reference ${"0".repeat(64)}: a defect of the renderer or of the oracle: fix it, never bless the reference to hide it`,
    ]);
    expect(io.errors).toStrictEqual(["error: visual oracle failed on vis against out: 1 problem(s)"]);
  });

  test("reads each file with the limit of its kind, as visual-cli does", () => {
    const io = memory(visualCorpus(squareImages().hash));
    expect(main(["visual", "vis", "out"], io)).toBe(0);
    expect(io.limits).toStrictEqual(
      new Map([
        ["vis/cases/square.json", MAX_VISUAL_CASE_BYTES],
        ["vis/references.json", MAX_VISUAL_REFERENCES_BYTES],
      ]),
    );
    expect(MAX_VISUAL_REFERENCES_BYTES).toBe(1024 * 1024);
  });

  test("names an input it cannot read, or a case name visual-cli refuses", () => {
    const missing = memory({ "vis/cases/square.json": SQUARE_CASE });
    expect(main(["visual", "vis", "out"], missing)).toBe(1);
    expect(missing.errors).toStrictEqual(["error: ENOENT: vis/references.json"]);
    const named = memory({ ...visualCorpus(squareImages().hash), "vis/cases/Square.json": SQUARE_CASE });
    expect(main(["visual", "vis", "out"], named)).toBe(1);
    expect(named.errors).toStrictEqual(["error: vis/cases/Square.json: not a case name (lowercase ASCII letters, digits, dots and hyphens, starting with a letter or a digit)"]);
  });

  test.each([[["visual"]], [["visual", "out"]], [["visual", "help"]], [["visual", "vis", "out", "more"]]])("refuses %j: a leading visual is always the keyword", (args) => {
    const io = memory(visualCorpus(squareImages().hash));
    expect(main(args, io)).toBe(2);
    expect(io.errors).toStrictEqual([
      `error: visual expects <visual conformance dir> <dir of exported images>, got ${String(args.length - 1)} argument(s) (see: pnpm --filter @poyetik/oracle exec node src/bin.ts help)`,
    ]);
    expect(io.lines).toStrictEqual([]);
  });

  test("still reads an audio corpus in a directory named visual, as ./visual", () => {
    const io = memory({});
    expect(main(["./visual", "out"], io)).toBe(1);
    expect(io.errors).toStrictEqual(["error: ENOENT: visual/references.json"]);
    const four = memory({});
    expect(main(["a", "b", "c", "d"], four)).toBe(2);
    expect(four.errors).toStrictEqual([
      "error: expected <conformance dir> <dir of exported WAV files>, or visual <visual conformance dir> <dir of exported images>, got 4 argument(s) (see: pnpm --filter @poyetik/oracle exec node src/bin.ts help)",
    ]);
  });

  test("refuses references that are not UTF-8, naming the file", () => {
    const io = memory({ ...visualCorpus(squareImages().hash), "vis/references.json": Uint8Array.from([0xff]) });
    expect(main(["visual", "vis", "out"], io)).toBe(1);
    expect(io.errors).toStrictEqual([`error: vis/references.json: ${wordsThrown(() => new TextDecoder("utf-8", { fatal: true }).decode(Uint8Array.from([0xff])))}`]);
  });

  test("names, in its remedies, the commands for the directories it judges", () => {
    const io = memory({
      ...visualCorpus(squareImages().hash),
      "vis/cases/fresh.json": SQUARE_CASE,
      "vis/cases/bad.json": "{}",
      "vis/cases/late.json": SQUARE_CASE,
      "vis/references.json": blessedReferences({ bad: "0".repeat(64), gone: "0".repeat(64), late: squareImages().hash, square: squareImages().hash }),
      "out/bad.rgba32f": squareImages().bytes,
    });
    expect(main(["visual", "vis", "out"], io)).toBe(1);
    expect(io.lines).toStrictEqual([
      `FAIL     bad: ${parseError("{}", "bad")}: fix the case file as visual-cli reads it (see: cargo run -p visual-cli -- read ${resolve("vis/cases/bad.json")})`,
      `FAIL     fresh: missing reference hash, exported images: a new case: review its images, then write its reference (see: cargo run -p visual-cli -- bless ${resolve("vis")})`,
      `FAIL     gone: missing case file, exported images: restore the case file, or remove what names it (see: git checkout HEAD -- ${resolve("vis/cases/gone.json")})`,
      `FAIL     late: missing exported images: export them (see: cargo run -p visual-cli -- export ${resolve("vis")} ${resolve("out")})`,
      `ok       square ${squareImages().hash}`,
    ]);
  });

  test("stops on one error line, printing no verdict, when an exported file cannot be read", () => {
    const files = memory({ ...visualCorpus(squareImages().hash), "vis/cases/b.json": SQUARE_CASE, "vis/references.json": blessedReferences({ b: squareImages().hash, square: squareImages().hash }) });
    // `b`'s exported file is listed, then cannot be opened.
    const io = { ...files, list: (dir: string): string[] => (dir === "out" ? ["b.rgba32f", "square.rgba32f"] : ["b.json", "square.json"]) };
    expect(main(["visual", "vis", "out"], io)).toBe(1);
    expect(io.lines).toStrictEqual([]);
    expect(io.errors).toStrictEqual(["error: ENOENT: out/b.rgba32f"]);
  });
});

// The time limit of the settling-vectors test, from the figures below, whose commits, CI runs,
// loads and exact commands are in `crates/xtask/README.md` ("The CLI test's limit, derived like
// with like"): a guard against a hang, never a tolerance. Every figure is in milliseconds, as the
// tool printed it, rounded to the nearest; each Mac figure is a pair, both runs, and the limit is
// the longest any choice of one run per pair gives.

/**
 * This file alone in a Stryker dry run on the maintainer's Mac at rest, with half 0 of the oracle's
 * mutation parts instrumented (xtask's `mutation_halves`, the slower half for this file), at the
 * commit that derived this limit first ("derive the CLI test's limit and date the proofs' cost"),
 * whose oracle this one changes by one argument of `isFewest`'s search: a bound of the test under
 * the instrumentation a mutation job runs it with, one Vitest worker, as Stryker runs it.
 */
const MAC_FILE_DRY_RUN_MS = [17_904, 17_961] as const;

/**
 * The test on the Mac at rest as CI's TypeScript part runs it, at the commit CI's figures were
 * taken at ("version 0.41.0"): the package's whole suite under coverage with Vitest's default for
 * CI's 4 CPUs, 3 workers.
 */
const MAC_COVERAGE_MS = [2_343, 2_367] as const;

/** The oracle's whole suite in a Stryker dry run on the Mac at rest, at that commit, one worker as on CI: half 0, then half 1. */
const MAC_DRY_RUN_MS = [
  [294_634, 297_674],
  [38_379, 39_193],
] as const;

/** One figure of a CI job, read from its log: the job, its runner's CPU model (shortened from the `Model name` its log's `lscpu` prints), and the time. */
interface CiFigure {
  /** The job's id. */
  readonly job: number;
  /** The runner's CPU model. */
  readonly model: string;
  /** The time, in milliseconds. */
  readonly ms: number;
}

/** The test under coverage in the jobs of the oracle's TypeScript part, each running the whole suite with 3 workers. */
const CI_COVERAGE: readonly CiFigure[] = [
  { job: 154_894_356_599, model: "Intel Xeon 6975P-C", ms: 3_323 },
  { job: 154_939_981_371, model: "AMD EPYC 9V45", ms: 3_191 },
  { job: 155_033_425_477, model: "AMD EPYC 9V74", ms: 5_246 },
  { job: 154_939_940_025, model: "AMD EPYC 7763", ms: 4_973 },
];

/** The whole suite's Stryker dry run, net, in the jobs of the oracle's mutation part of each half: half 0, then half 1. */
const CI_DRY_RUN: readonly [readonly CiFigure[], readonly CiFigure[]] = [
  [
    { job: 154_894_356_748, model: "Intel Xeon 6975P-C", ms: 285_518 },
    { job: 154_997_496_865, model: "AMD EPYC 9V45", ms: 233_456 },
    { job: 155_047_310_122, model: "Intel Xeon 6975P-C", ms: 288_744 },
    { job: 154_939_939_897, model: "AMD EPYC 9V74", ms: 328_470 },
  ],
  [
    { job: 154_894_356_595, model: "AMD EPYC 7763", ms: 60_217 },
    { job: 154_984_768_732, model: "Intel Xeon Platinum 8573C", ms: 53_213 },
    { job: 155_035_944_728, model: "Intel Xeon 6975P-C", ms: 37_216 },
    { job: 154_939_940_000, model: "AMD EPYC 9V45", ms: 52_593 },
  ],
];

/**
 * The limit from one run of each Mac pair: the Mac's bound of the test (`file`), as slow as the
 * slowest CI job seen, with a margin. Each ratio is a CI job's time over the Mac's for the same
 * measure, run the same way (the same command, workers and commit): the test under coverage
 * (`coverage`) or the whole suite's dry run of a half (`dryRuns`). The margin is a chosen rule,
 * not a derivation: the slowest ratio over the median of all the ratios, both kinds pooled, the
 * spread of the jobs seen above their middle, allowed once more above the slowest, for a runner
 * slower than any seen; its precondition, that the jobs seen span the runners CI draws, is not
 * proven by so few. A median that rises, slower typical runners, shrinks the limit.
 */
function limitOf(file: number, coverage: number, dryRuns: readonly [number, number]): number {
  const ratios = [
    ...CI_COVERAGE.map(({ ms }) => ms / coverage),
    ...CI_DRY_RUN[0].map(({ ms }) => ms / dryRuns[0]),
    ...CI_DRY_RUN[1].map(({ ms }) => ms / dryRuns[1]),
  ].toSorted((left, right) => left - right);
  const slowest = Math.max(...ratios);
  const median = (Number(ratios[Math.floor((ratios.length - 1) / 2)]) + Number(ratios[Math.floor(ratios.length / 2)])) / 2;
  return Math.ceil(file * slowest * (slowest / median));
}

/** The limit: the longest {@link limitOf} gives over every choice of one run per Mac pair. */
const SETTLING_VECTORS_LIMIT_MS = Math.max(
  ...MAC_FILE_DRY_RUN_MS.flatMap((file) =>
    MAC_COVERAGE_MS.flatMap((coverage) => MAC_DRY_RUN_MS[0].flatMap((half0) => MAC_DRY_RUN_MS[1].map((half1) => limitOf(file, coverage, [half0, half1])))),
  ),
);

describe("main, settling-vectors", () => {
  // Each plan scans the under-read and conditions a fit, and each case's fewest frames are found by
  // `vectorOf`'s upward search from its start plus the tail, by doubled gaps and then a bisection
  // of the last: at most one plan past the probe for a start that does not move, and for a slow
  // release up to the budget the generator's test derives; slow under Stryker's instrumentation,
  // given its time.
  test("prints the vectors of the matrix's rates, line by line, the file's final newline the last line's", () => {
    // One generation only, read back as the file is read: the layout the generator writes, the
    // cases chosen for the rate in their order (each plan held to the oracle's by the vectors'
    // own test), so that its work is that of one rate's vectors, once.
    const matrix = { sample_rates: [8000] };
    const io = memory({ "matrix.json": JSON.stringify(matrix) });
    expect(main(["settling-vectors", "matrix.json"], io)).toBe(0);
    const vectors = readVectors(`${io.lines.join("\n")}\n`);
    expect(vectors.map((vector): unknown => (typeof vector === "object" && vector !== null ? Reflect.get(vector, "name") : undefined))).toStrictEqual(chosen([8000]).map((choice) => choice.name));
    expect(io.lines[0]).toBe("{");
    expect(io.lines.at(-1)).toBe("}");
    expect(io.errors).toStrictEqual([]);
    expect(io.limits).toStrictEqual(new Map([["matrix.json", 64 * 1024]]));
  }, SETTLING_VECTORS_LIMIT_MS);

  test("refuses any count of arguments but one, as a usage error", () => {
    for (const args of [["settling-vectors"], ["settling-vectors", "a.json", "b.json"]]) {
      const io = memory({});
      expect(main(args, io)).toBe(2);
      expect(io.errors).toStrictEqual([`error: settling-vectors expects <test matrix>, got ${String(args.length - 1)} argument(s) (see: pnpm --filter @poyetik/oracle exec node src/bin.ts help)`]);
      expect(io.lines).toStrictEqual([]);
    }
  });

  test("names the matrix it cannot read or whose rates it refuses, printing nothing", () => {
    const missing = memory({});
    expect(main(["settling-vectors", "matrix.json"], missing)).toBe(1);
    expect(missing.errors).toStrictEqual(["error: settling vectors not written from matrix.json: ENOENT: matrix.json"]);
    const rates = memory({ "matrix.json": JSON.stringify({ sample_rates: [8000, 0.5] }) });
    expect(main(["settling-vectors", "matrix.json"], rates)).toBe(1);
    expect(rates.errors).toStrictEqual(["error: settling vectors not written from matrix.json: the test matrix holds a sample rate that is not a whole positive number: 0.5"]);
    expect(rates.lines).toStrictEqual([]);
    const thrown = memory({ "m\u001b[2J.json": "{}" });
    expect(main(["settling-vectors", "m\u001b[2J.json"], thrown)).toBe(1);
    expect(thrown.errors).toStrictEqual(["error: settling vectors not written from m\\u{1b}[2J.json: the test matrix holds no list of sample_rates"]);
  });

  test("names what is thrown even when it is not an Error of this realm", () => {
    const io = { ...memory({}), readBytes: (): Uint8Array => {
      throw runInNewContext("new Error('no matrix')");
    } };
    const errors: string[] = [];
    expect(main(["settling-vectors", "matrix.json"], { ...io, err: (line) => errors.push(line) })).toBe(1);
    expect(errors).toStrictEqual(["error: settling vectors not written from matrix.json: Error: no matrix"]);
  });
});

describe("untrusted text in its output", () => {
  /** Asserts that every line `io` printed holds no character that could drive a terminal or break the line, and is bounded. */
  function expectSafeLines(io: { lines: string[]; errors: string[] }): void {
    for (const line of [...io.lines, ...io.errors]) {
      expect(firstUnsafe(line)).toBeUndefined();
      expect(Array.from(line).length).toBeLessThanOrEqual("error: ".length + 1000);
    }
  }

  test("escapes a references key holding a terminal sequence or a line break, one line per problem", () => {
    const io = memory(corpus({ tone: hashes(), "\u001b[2J\nFAIL     forged": hashes() }));
    expect(main(["conf", "wav"], io)).toBe(1);
    expect(io.lines).toStrictEqual([
      // The name escaped in the hint too, quoted as one word of a shell.
      `FAIL     \\u{1b}[2J\\u{a}FAIL     forged: missing case file, expectations: restore the case file, or remove what names it (see: git checkout HEAD -- '${resolve("conf/cases")}/\\u{1b}[2J\\u{a}FAIL     forged.json')`,
      expect.stringMatching(/^ok {7}tone binary64 /),
      expect.stringMatching(/^ok {7}tone binary64-as-binary32 /),
      expect.stringMatching(/^ok {7}tone binary32 /),
    ]);
    expect(io.errors).toStrictEqual(["error: oracle failed on conf against wav: 1 problem(s)"]);
  });

  test("escapes and bounds an invalid references key of a million characters", () => {
    const key = `${"k".repeat(1_000_000)}\u202e`;
    const io = memory(corpus({ tone: hashes(), [key]: "x" }));
    expect(main(["conf", "wav"], io)).toBe(1);
    expect(io.lines).toStrictEqual([]);
    // "error: invalid conformance input: references.json: " and the key, the line cut at 1,000 characters.
    expect(io.errors).toStrictEqual([`error: invalid conformance input: references.json: ${"k".repeat(948)}…`]);
  });

  test("escapes the excerpt of a file the JSON parser quotes", () => {
    const io = memory({ ...corpus({}), "conf/references.json": "[1,\u001b[31m\u202e]" });
    // V8 quotes the text it could not read: raw bytes of the file.
    expect(wordsThrown(() => JSON.parse("[1,\u001b[31m\u202e]"))).toContain("\u001b[31m\u202e");
    expect(main(["conf", "wav"], io)).toBe(1);
    expect(io.errors).toHaveLength(1);
    expect(io.errors[0]).toMatch(/^error: conf\/references\.json: SyntaxError: /);
    expectSafeLines(io);
  });

  test("escapes a chunk id read from a WAV file", () => {
    // A last chunk whose id is ESC [ 2 J and whose size runs past the end of the file.
    const wav = makeWav({ rate: 8000, channels: 1, samples: sineSamples(1, 32, 8000, 1000), trailer: [0x1b, 0x5b, 0x32, 0x4a, 0xff, 0xff, 0, 0] });
    const io = memory({ ...corpus({ tone: hashes() }), "wav/tone.binary32.wav": wav });
    expect(main(["conf", "wav"], io)).toBe(1);
    expect(io.lines[2]).toBe(
      `FAIL     tone binary32: invalid WAV file: chunk "\\u{1b}[2J" extends past the end of the file: export it again (see: cargo run -p audio-cli -- export ${resolve("conf")} ${resolve("wav")})`,
    );
  });
});

describe("readJson", () => {
  test("parses a JSON file", () => {
    expect(readJson(memory({ "a.json": '{"x":[1]}' }), "a.json", 9)).toStrictEqual({ x: [1] });
  });

  test("reads a text exactly, its byte order mark kept, and names the file with the decoder's error as the cause", () => {
    expect(readExactText(memory({ "a.json": Uint8Array.from([0xef, 0xbb, 0xbf, 0x7b]) }), "a.json", 9)).toBe("\uFEFF{");
    let thrown: unknown;
    try {
      readExactText(memory({ "b.json": Uint8Array.from([0xff]) }), "b.json", 9);
    } catch (error) {
      thrown = error;
    }
    const failure = thrown instanceof Error ? thrown : undefined;
    expect(failure?.message).toBe(`b.json: ${wordsThrown(() => new TextDecoder("utf-8", { fatal: true }).decode(Uint8Array.from([0xff])))}`);
    expect(failure?.cause).toBeInstanceOf(TypeError);
  });

  test("names the file and keeps the parser's error as the cause", () => {
    let thrown: unknown;
    try {
      readJson(memory({ "a.json": "{" }), "a.json", 9);
    } catch (error) {
      thrown = error;
    }
    const failure = thrown instanceof Error ? thrown : undefined;
    expect(failure?.message).toMatch(/^a\.json: SyntaxError: /);
    expect(failure?.cause).toBeInstanceOf(SyntaxError);
  });

  test("refuses bytes that are not UTF-8, naming the file, instead of replacing them", () => {
    // "{}" with an invalid byte inside: a lenient decoder reads it as "{\uFFFD}".
    for (const bytes of [[0x7b, 0xff, 0x7d], [0x7b, 0x7d, 0xc3]]) {
      let thrown: unknown;
      try {
        readJson(memory({ "a.json": new Uint8Array(bytes) }), "a.json", 9);
      } catch (error) {
        thrown = error;
      }
      const failure = thrown instanceof Error ? thrown : undefined;
      expect(failure?.message).toBe("a.json: TypeError: The encoded data was not valid for encoding utf-8");
      expect(failure?.cause).toBeInstanceOf(TypeError);
    }
  });
});

/** Streams that are real event emitters (an `error` nobody listens to throws), and what reached them. */
function streams(): { stdout: EventEmitter; stderr: EventEmitter & { write: (text: string) => boolean }; written: string[]; failures: number[] } {
  const written: string[] = [];
  const failures: number[] = [];
  return {
    stdout: new EventEmitter(),
    stderr: Object.assign(new EventEmitter(), {
      write: (text: string): boolean => {
        written.push(text);
        return true;
      },
    }),
    written,
    failures,
  };
}

/** Guards `target`'s streams, counting the failures reported. */
function guard(target: ReturnType<typeof streams>): void {
  guardStreams(target.stdout, target.stderr, () => {
    target.failures.push(1);
  });
}

describe("guardStreams", () => {
  test("drops a closed stdout silently", () => {
    const target = streams();
    guard(target);
    target.stdout.emit("error", Object.assign(new Error("write EPIPE"), { code: "EPIPE" }));
    expect(target.written).toStrictEqual([]);
    expect(target.failures).toStrictEqual([]);
  });

  test("turns any other stdout error into one error line and a failure", () => {
    const target = streams();
    guard(target);
    target.stdout.emit("error", Object.assign(new Error("write EIO"), { code: "EIO" }));
    expect(target.written).toStrictEqual(["error: cannot write to stdout: EIO\n"]);
    expect(target.failures).toStrictEqual([1]);
    const plain = streams();
    guard(plain);
    plain.stdout.emit("error", new Error("broken"));
    expect(plain.written).toStrictEqual(["error: cannot write to stdout: broken\n"]);
    expect(plain.failures).toStrictEqual([1]);
    const numbered = streams();
    guard(numbered);
    numbered.stdout.emit("error", Object.assign(new Error("odd"), { code: 5 }));
    expect(numbered.written).toStrictEqual(["error: cannot write to stdout: odd\n"]);
    // A runtime's text, a newline in it and longer than a line: one line of 1000 characters.
    const long = streams();
    guard(long);
    long.stdout.emit("error", new Error(`a\nb${"x".repeat(2000)}`));
    expect(long.written).toStrictEqual([`error: cannot write to stdout: a\\u{a}b${"x".repeat(961)}…\n`]);
  });

  test("ignores a broken stderr: the exit code still tells", () => {
    const target = streams();
    guard(target);
    target.stderr.emit("error", Object.assign(new Error("write EPIPE"), { code: "EPIPE" }));
    target.stderr.emit("error", Object.assign(new Error("write EIO"), { code: "EIO" }));
    expect(target.written).toStrictEqual([]);
    expect(target.failures).toStrictEqual([]);
  });
});

