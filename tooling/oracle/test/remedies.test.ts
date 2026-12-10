// Every kind of problem the audio judge reports, each asserted as the line it prints, and every
// hint of that line followed until the corpus passes again (CLAUDE.md: a hint is a command).
//
// A scratch repository, whose path holds a space and a quote (the shared test matrix's
// `hint_repository`), holds one real case of the corpus, `sine-0-hz`, with its patch, its
// expectations, its references and the algorithm versions, committed; its WAV files are exported
// beside it, untracked, as the check exports the corpus's. Each row damages that state, asserts
// every FAIL line the oracle then prints, does what the remedy says in words (a file removed),
// then follows each hint through a POSIX shell from each directory of the matrix, the damage
// staged and not; the oracle passes again. A hint that rewrites the references of the
// repository itself, `cargo xtask bless`, is followed by what it runs on a corpus, audio-cli's
// bless given a spent record of null (`cargo xtask help`): the test never writes outside its own
// directory. A hint `cargo run -p audio-cli -- <arguments>` runs through the shell as written,
// cargo's audio-cli in its place.
//
// The audio-cli it runs is the one cargo builds from the current source before the tests and
// names (`cargo build --message-format=json`), copied at once into the test's own directory and
// run from there, as the visual differential test runs visual-cli; the check's conformance
// export builds it unoptimized before this package's checks, so that the build is already done.
import { execFileSync, spawnSync } from "node:child_process";
import { copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { devNull, tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, describe, expect, test } from "vitest";
import { main } from "../src/cli.ts";
import { listNames, readBounded, withFile } from "../src/files.ts";
import { makeWav } from "./fixtures.ts";

/** The case every row damages: the smallest of the corpus, a silent sine of two channels. */
const CASE = "sine-0-hz";

/** The root of the repository, found by walking up, since mutation testing runs the tests from a copy nested deeper. */
const REPOSITORY = ((): string => {
  for (let folder = new URL("./", import.meta.url); folder.pathname !== "/"; folder = new URL("../", folder)) {
    if (existsSync(new URL("conformance/test-matrix.json", folder))) {
      return folder.pathname;
    }
  }
  throw new Error("conformance/test-matrix.json not found");
})();

/** Where a hint runs, from the shared test matrix: every directory with the damage staged or not, in a repository of that name. */
const HINT_RUNS = ((): { readonly repository: string; readonly runs: readonly { readonly directory: string; readonly staged: boolean }[] } => {
  const matrix: unknown = JSON.parse(readFileSync(join(REPOSITORY, "conformance", "test-matrix.json"), "utf8"));
  const value = (key: string): unknown => Reflect.get(Object(matrix), key);
  const [repository, directories, staged] = [value("hint_repository"), value("hint_directories"), value("hint_staged")];
  if (typeof repository !== "string" || !Array.isArray(directories) || !directories.every((item) => typeof item === "string") || !Array.isArray(staged) || !staged.every((item) => typeof item === "boolean")) {
    throw new Error("invalid test matrix: where a hint runs");
  }
  return { repository, runs: directories.flatMap((directory) => staged.map((state) => ({ directory, staged: state }))) };
})();

/**
 * The variables under which a test runs git without the machine's or the user's
 * configuration: a copy of xtask's `HERMETIC_GIT` (`crates/xtask/src/runner.rs`), which its
 * hermetic git gate holds this file to. `GIT_CONFIG_GLOBAL` needs git 2.32 or later, an older
 * git ignoring it silently (the preflight's refusal of an older git is #24 step 153).
 */
const HERMETIC_GIT: Readonly<Record<string, string>> = {
  "GIT_CONFIG_NOSYSTEM": "1",
  "GIT_CONFIG_GLOBAL": devNull,
  "GIT_ATTR_NOSYSTEM": "1",
  "XDG_CONFIG_HOME": devNull,
};

/**
 * The variables git sets for a hook that name one repository, never passed on, so that the
 * process running the tests leaks none in: a copy of xtask's `LOCAL_GIT_VARIABLES`, which its
 * hermetic git gate holds this file to.
 */
const LOCAL_GIT_VARIABLES: readonly string[] = [
  "GIT_ALTERNATE_OBJECT_DIRECTORIES",
  "GIT_CONFIG",
  "GIT_CONFIG_PARAMETERS",
  "GIT_CONFIG_COUNT",
  "GIT_OBJECT_DIRECTORY",
  "GIT_DIR",
  "GIT_WORK_TREE",
  "GIT_IMPLICIT_WORK_TREE",
  "GIT_GRAFT_FILE",
  "GIT_INDEX_FILE",
  "GIT_REPLACE_REF_BASE",
  "GIT_PREFIX",
  "GIT_SHALLOW_FILE",
  "GIT_COMMON_DIR",
];

/** The environment of a process a test starts: this process's, without git's local variables, under {@link HERMETIC_GIT}, a home of `home`. */
function hermetic(home: string): NodeJS.ProcessEnv {
  const kept = Object.entries(process.env).filter(([name]) => !LOCAL_GIT_VARIABLES.includes(name));
  return { ...Object.fromEntries(kept), ...HERMETIC_GIT, HOME: home };
}

/** The directory of this file's runs, removed after the tests. */
const scratch = mkdtempSync(join(tmpdir(), "oracle-remedies-"));

/** The audio-cli cargo builds from the current source, copied into {@link scratch}. */
let audioCli = "";

afterAll(() => {
  rmSync(scratch, { recursive: true, force: true });
});

/** Reads a field of a JSON value, or undefined when it is not an object holding it. */
function field(json: unknown, key: string): unknown {
  return typeof json === "object" && json !== null ? Reflect.get(json, key) : undefined;
}

/**
 * The executable a line of cargo's JSON messages names for audio-cli's binary, or undefined for
 * any other message: a `compiler-artifact` whose target is the `audio-cli` binary.
 */
function audioCliExecutable(line: string): string | undefined {
  let message: unknown;
  try {
    message = JSON.parse(line);
  } catch {
    // cargo writes only JSON on stdout with --message-format=json: no other line is a message.
    return undefined;
  }
  const target = field(message, "target");
  const kinds = field(target, "kind");
  const executable = field(message, "executable");
  const binary = field(message, "reason") === "compiler-artifact" && field(target, "name") === "audio-cli" && Array.isArray(kinds) && kinds.includes("bin");
  return binary && typeof executable === "string" ? executable : undefined;
}

beforeAll(() => {
  const built = spawnSync("cargo", ["build", "--package", "audio-cli", "--locked", "--quiet", "--message-format=json"], { cwd: REPOSITORY, encoding: "utf8", maxBuffer: 1 << 26 });
  expect(built.status, built.stderr).toBe(0);
  const executables = built.stdout.split("\n").flatMap((line) => audioCliExecutable(line) ?? []);
  expect(executables).toHaveLength(1);
  audioCli = join(scratch, "audio-cli");
  copyFileSync(executables[0] ?? "", audioCli);
}, 600_000);

/** What the oracle printed for a corpus: its exit code, the FAIL lines, and how many renders passed. */
interface Judged {
  /** The exit code. */
  readonly status: number;
  /** Every line that is not a pass. */
  readonly failed: readonly string[];
  /** How many renders passed. */
  readonly passed: number;
}

/** A repository of one run: where it stands, its corpus judged, and how a hint is followed in it. */
interface Repository {
  /** Where it stands. */
  readonly root: string;
  /** The conformance directory, `conf` in it. */
  readonly conf: string;
  /** The directory of the exported WAV files, `out` in it. */
  readonly out: string;
  /** Judges the corpus, as the oracle's command does. */
  readonly judge: () => Judged;
  /** Runs `command`, a hint, through a POSIX shell in `directory` of the repository. */
  readonly follow: (command: string, directory: string) => void;
  /** Stages the conformance directory as it stands. */
  readonly stage: () => void;
}

/** Runs `body` in a fresh repository holding {@link CASE} committed and its WAV files exported, removed afterwards. */
function withRepository(body: (repository: Repository) => void): void {
  const root = mkdtempSync(join(scratch, `${HINT_RUNS.repository}-`));
  const [conf, out] = [join(root, "conf"), join(root, "out")];
  const shell = (cwd: string, command: string): void => {
    execFileSync("sh", ["-c", command], { cwd, env: hermetic(root), stdio: "pipe" });
  };
  const judge = (): Judged => {
    const lines: string[] = [];
    const status = main([conf, out], { readBytes: readBounded, withFile, list: listNames, out: (line) => lines.push(line), err: () => undefined });
    return { status, failed: lines.filter((line) => !line.startsWith("ok ")), passed: lines.filter((line) => line.startsWith("ok ")).length };
  };
  try {
    const source = join(REPOSITORY, "conformance");
    mkdirSync(join(conf, "cases"), { recursive: true });
    mkdirSync(join(conf, "patches"));
    cpSync(join(source, "cases", `${CASE}.json`), join(conf, "cases", `${CASE}.json`));
    cpSync(join(source, "patches", `${CASE}.json`), join(conf, "patches", `${CASE}.json`));
    cpSync(join(source, "algorithms.json"), join(conf, "algorithms.json"));
    for (const file of ["references.json", "expectations.json"]) {
      const whole: unknown = JSON.parse(readFileSync(join(source, file), "utf8"));
      writeFileSync(join(conf, file), `${JSON.stringify({ [CASE]: field(whole, CASE) }, null, 2)}\n`);
    }
    shell(root, "git -c user.name=oracle -c user.email=oracle@example.invalid init -q && git add conf && git -c user.name=oracle -c user.email=oracle@example.invalid commit -q -m corpus");
    execFileSync(audioCli, ["export", conf, out], { env: hermetic(root), stdio: "pipe" });
    expect(judge(), "the corpus passes before its damage").toStrictEqual({ status: 0, failed: [], passed: 3 });
    body({
      root,
      conf,
      out,
      judge,
      follow: (command, directory) => {
        mkdirSync(join(root, directory), { recursive: true });
        if (command === "cargo xtask bless") {
          const record = join(root, "spent.json");
          writeFileSync(record, "null\n");
          execFileSync(audioCli, ["bless", conf, "--spent", record], { env: hermetic(root), stdio: "pipe" });
        } else {
          const prefix = "cargo run -p audio-cli -- ";
          shell(join(root, directory), command.startsWith(prefix) ? `'${audioCli.replaceAll("'", "'\\''")}' ${command.slice(prefix.length)}` : command);
        }
      },
      stage: () => {
        shell(root, "git add -A conf");
      },
    });
  } finally {
    rmSync(root, { recursive: true });
  }
}

/** `value` as an object to spread, or an empty one when it is none. */
function members(value: unknown): object {
  return typeof value === "object" && value !== null ? value : {};
}

/** `path` as one word of a shell, as the oracle quotes it in a hint. */
function word(path: string): string {
  return /^[A-Za-z0-9_./-]+$/u.test(path) ? path : `'${path.replaceAll("'", "'\\''")}'`;
}

/** The hints of a line, each command as written. */
function hints(line: string): string[] {
  return [...line.matchAll(/\(see: (?<command>[^)]+)\)$/gu)].map((hint) => hint.groups?.["command"] ?? "");
}

/** A row of the table: the damage, every FAIL line it gives, and what the remedy says in words, done before its hints. */
interface Row {
  /** Damages the corpus of `repository`. */
  readonly damage: (repository: Repository) => void;
  /** Every FAIL line the oracle prints, given the repository's directories and the commands as the oracle names them. */
  readonly lines: (where: { readonly conf: string; readonly exported: string; readonly restore: (...paths: readonly string[]) => string }) => readonly string[];
  /** What the remedy says in words, done before following its hints. */
  readonly before?: (repository: Repository) => void;
}

/** What the judge says of a defect: no hint, since no command remedies it. */
const DEFECT = "a defect of the engine or of the oracle: fix it, never bless the reference to hide it";

/** The rows, by the kind of problem: each line asserted whole. */
const ROWS: Readonly<Record<string, Row>> = {
  "a file named after no render format": {
    damage: ({ out }) => {
      writeFileSync(join(out, `${CASE}.binary16.wav`), "");
    },
    lines: ({ exported }) => [`FAIL     ${CASE}.binary16.wav: named after no render format (binary64, binary64-as-binary32, binary32): no file the export writes: remove it, then export again (see: ${exported})`],
    before: ({ out }) => {
      rmSync(join(out, `${CASE}.binary16.wav`));
    },
  },
  "WAV files of no case": {
    damage: ({ out }) => {
      cpSync(join(out, `${CASE}.binary64.wav`), join(out, "gone.binary64.wav"));
    },
    lines: ({ exported }) => [`FAIL     gone: missing case file, reference hashes, expectations: not a case of the corpus: remove its WAV files, then export again (see: ${exported})`],
    before: ({ out }) => {
      rmSync(join(out, "gone.binary64.wav"));
    },
  },
  "a case file removed": {
    damage: ({ conf }) => {
      rmSync(join(conf, "cases", `${CASE}.json`));
    },
    lines: ({ conf, restore }) => [`FAIL     ${CASE}: missing case file: restore the case file, or remove what names it (see: ${restore(join(conf, "cases", `${CASE}.json`))})`],
  },
  "expectations removed": {
    damage: ({ conf }) => {
      writeFileSync(join(conf, "expectations.json"), "{}\n");
    },
    lines: ({ conf, restore }) => [`FAIL     ${CASE}: missing expectations: write its expectations, or restore them (see: ${restore(join(conf, "expectations.json"))})`],
  },
  "a new case, no reference": {
    damage: ({ conf }) => {
      writeFileSync(join(conf, "references.json"), "{}\n");
    },
    lines: () => [`FAIL     ${CASE}: missing reference hashes: a new case: review its renders, then write its references (see: cargo xtask bless)`],
  },
  "a case file the oracle cannot read": {
    damage: ({ conf }) => {
      writeFileSync(join(conf, "cases", `${CASE}.json`), "{}\n");
    },
    lines: ({ conf, restore }) => [
      `FAIL     ${CASE}: invalid conformance input: ${CASE}: sample_rate is not a finite number: fix the case file as conformance/README.md specifies, or restore it (see: ${restore(join(conf, "cases", `${CASE}.json`))})`,
    ],
  },
  "a case and expectations that disagree": {
    damage: ({ conf }) => {
      const expectations: unknown = JSON.parse(readFileSync(join(conf, "expectations.json"), "utf8"));
      const expected = field(expectations, CASE);
      writeFileSync(join(conf, "expectations.json"), JSON.stringify({ [CASE]: { ...members(expected), channels: [{ sine: { frequency: 0, amplitude: 1, phase: 0 } }, { unmeasured: "why it is not measured" }] } }));
    },
    lines: ({ conf, restore }) => [
      `FAIL     ${CASE}: invalid conformance input: an unmeasured case is unmeasured on every channel: make the case and its expectations agree, or restore both (see: ${restore(join(conf, "cases", `${CASE}.json`), join(conf, "expectations.json"))})`,
    ],
  },
  "a WAV file missing": {
    damage: ({ out }) => {
      rmSync(join(out, `${CASE}.binary32.wav`));
    },
    lines: ({ exported }) => [`FAIL     ${CASE} binary32: missing WAV file: export it (see: ${exported})`],
  },
  "a WAV file cut short": {
    damage: ({ out }) => {
      writeFileSync(join(out, `${CASE}.binary32.wav`), readFileSync(join(out, `${CASE}.binary32.wav`)).subarray(0, 3));
    },
    lines: ({ exported }) => [`FAIL     ${CASE} binary32: invalid WAV file: not a RIFF WAVE file: export it again (see: ${exported})`],
  },
  "a WAV file of a channel less than the expectations": {
    damage: ({ out }) => {
      writeFileSync(join(out, `${CASE}.binary32.wav`), makeWav({ rate: 48_000, channels: 1, samples: Array.from({ length: 1000 }, () => 0) }));
    },
    lines: ({ exported }) => [`FAIL     ${CASE} binary32: channels (expectations): the WAV file has 1, expected 2: export it again; if this stays, make the case's expectations agree with it (see: ${exported})`],
  },
};

/** The reference of {@link CASE} in binary64, as the corpus of the repository holds it: a fixed fact, read once. */
const REFERENCE = ((): string => {
  const references: unknown = JSON.parse(readFileSync(join(REPOSITORY, "conformance", "references.json"), "utf8"));
  const hash = field(field(references, CASE), "binary64");
  if (typeof hash !== "string") {
    throw new Error(`conformance/references.json holds no binary64 reference of ${CASE}`);
  }
  return hash;
})();

describe("the audio judge's remedies", () => {
  test("holds a place from the root and from below, staged and not", () => {
    expect(new Set(HINT_RUNS.runs.map(({ directory, staged }) => `${String(directory === "")} ${String(staged)}`)).size).toBe(4);
  });

  test.each(HINT_RUNS.runs)("names each problem's remedy, its hints followed as written from '$directory', staged: $staged, until the corpus passes", ({ directory, staged }) => {
    for (const [kind, row] of Object.entries(ROWS)) {
      withRepository((repository) => {
        const { conf, out } = repository;
        row.damage(repository);
        if (staged) {
          repository.stage();
        }
        const restore = (...paths: readonly string[]): string => `git checkout HEAD -- ${paths.map(word).join(" ")}`;
        const lines = row.lines({ conf, exported: `cargo run -p audio-cli -- export ${word(conf)} ${word(out)}`, restore });
        const judged = repository.judge();
        expect([judged.status, judged.failed], kind).toStrictEqual([1, lines]);
        row.before?.(repository);
        for (const hint of lines.flatMap(hints)) {
          repository.follow(hint, directory);
        }
        expect(repository.judge(), kind).toStrictEqual({ status: 0, failed: [], passed: 3 });
      });
    }
  }, 600_000);

  test("names a defect with no hint, never a bless, where a hash differs from its reference", () => {
    withRepository(({ conf, judge }) => {
      const references: unknown = JSON.parse(readFileSync(join(conf, "references.json"), "utf8"));
      writeFileSync(join(conf, "references.json"), JSON.stringify({ [CASE]: { ...members(field(references, CASE)), binary64: "0".repeat(64) } }));
      expect(judge()).toStrictEqual({ status: 1, failed: [`FAIL     ${CASE} binary64: hash: the WAV file hashes to ${REFERENCE}, the reference is ${"0".repeat(64)}: ${DEFECT}`], passed: 2 });
    });
  });

  test("names the corpus to restore when it holds no case, then the export", () => {
    withRepository(({ conf, out, judge, follow }) => {
      rmSync(conf, { recursive: true });
      rmSync(out, { recursive: true });
      mkdirSync(out);
      mkdirSync(join(conf, "cases"), { recursive: true });
      writeFileSync(join(conf, "references.json"), "{}");
      writeFileSync(join(conf, "expectations.json"), "{}");
      const restored = `git checkout HEAD -- ${word(conf)}`;
      expect(judge()).toStrictEqual({ status: 1, failed: [`FAIL     the corpus has no case: restore the corpus (see: ${restored})`], passed: 0 });
      follow(restored, "");
      const exported = `cargo run -p audio-cli -- export ${word(conf)} ${word(out)}`;
      expect(judge().failed).toStrictEqual(["binary64", "binary64-as-binary32", "binary32"].map((format) => `FAIL     ${CASE} ${format}: missing WAV file: export it (see: ${exported})`));
      follow(exported, "");
      expect(judge()).toStrictEqual({ status: 0, failed: [], passed: 3 });
    });
  });
});
