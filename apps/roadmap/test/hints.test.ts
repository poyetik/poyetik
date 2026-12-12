// Every hint of the roadmap CLI followed as a user would: run by a shell from a subdirectory
// whose path holds a space and every character a shell reads between double quotes or on
// history expansion (`'`, `"`, `$`, a backquote, `!`), in a repository of its own whose root
// holds the workspace's own `roadmap` script, so that a hint that runs only from apps/roadmap,
// or names a path a shell would read otherwise, fails.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, renameSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { devNull, tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { MANIFEST, manifestScripts } from "@poyetik/config/manifest";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { serializeBoard, type Board } from "../src/lib/board.ts";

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

/** The roadmap's package, whose CLI the scratch repository's `apps/roadmap` links to. */
const PACKAGE = fileURLToPath(new URL("..", import.meta.url));

/**
 * The workspace's root: the nearest folder above the package that holds pnpm-workspace.yaml,
 * found from wherever the package runs (Stryker's sandbox sits deeper inside it).
 */
function workspaceRoot(): string {
  let folder = dirname(PACKAGE);
  while (!existsSync(join(folder, "pnpm-workspace.yaml"))) {
    const parent = dirname(folder);
    if (parent === folder) {
      throw new Error(`no pnpm-workspace.yaml above ${PACKAGE}`);
    }
    folder = parent;
  }
  return folder;
}

/** The root's `roadmap` script, read from the workspace's own package.json: the script the hints run. */
const ROOT_SCRIPT = manifestScripts(pathToFileURL(`${workspaceRoot()}/`))["roadmap"];

/** A board of one card whose only step is in block 3, below which blocks 1 and 2 hold none: a gap. */
const GAPPED: Board = {
  version: 1,
  title: "Hints",
  nextId: 2,
  cards: [{ id: 1, title: "Gapped", description: "", column: "doing", milestone: "", createdAt: "2031-07-09", updatedAt: "2031-07-09", steps: [{ title: "Late", done: false, block: 3 }] }],
};

/** A board of one card whose only step is in no block: `validate` accepts it, so that a restore is seen to succeed. */
const PLAIN: Board = {
  version: 1,
  title: "Hints",
  nextId: 2,
  cards: [{ id: 1, title: "Plain", description: "", column: "doing", milestone: "", createdAt: "2031-07-09", updatedAt: "2031-07-09", steps: [{ title: "Early", done: false }] }],
};

/** The scratch repository, its path holding a space and the characters a shell reads; removed after each test. */
let root = "";
/** The subdirectory every command and hint runs from. */
let subdirectory = "";

/** What a command run by the shell did: its exit status and its output. */
interface Ran {
  /** Its exit status. */
  readonly status: number;
  /** Its standard output. */
  readonly stdout: string;
  /** Its standard error. */
  readonly stderr: string;
}

/**
 * How long one command may run: pnpm starting the JavaScript runtime, which runs the CLI, took well under a second
 * on a loaded 10-core Mac (2026-12-10); a hanging child fails its test at this bound, never
 * holding the worker past it.
 */
const COMMAND_TIMEOUT_MS = 60_000;

/**
 * Runs `command` by a POSIX shell in the subdirectory, git hermetic, the board the scratch
 * repository's (or `board`, as `ROADMAP_FILE` names it), and a home of its own. A command the
 * timeout or a signal ends is a failure naming it.
 */
function shell(command: string, board: string = join(root, "board.json"), extra: Readonly<Record<string, string>> = {}): Ran {
  const kept = Object.entries(process.env).filter(([name]) => !LOCAL_GIT_VARIABLES.includes(name));
  // XDG_CONFIG_HOME an empty folder of the scratch repository's, where git and pnpm find no
  // configuration either: pnpm warns on /dev/null, which is no folder.
  const env = { ...Object.fromEntries(kept), ...HERMETIC_GIT, HOME: root, XDG_CONFIG_HOME: join(root, ".config"), ROADMAP_FILE: board, ...extra };
  try {
    const stdout = execFileSync("sh", ["-c", command], { cwd: subdirectory, env, stdio: "pipe", encoding: "utf8", timeout: COMMAND_TIMEOUT_MS });
    return { status: 0, stdout, stderr: "" };
  } catch (error: unknown) {
    const field = (name: string): unknown => Reflect.get(Object(error), name);
    const [status, signal, stdout, stderr] = [field("status"), field("signal"), field("stdout"), field("stderr")];
    if (typeof signal === "string") {
      throw new Error(`${command} was ended by ${signal}`, { cause: error });
    }
    if (typeof status !== "number" || typeof stdout !== "string" || typeof stderr !== "string") {
      throw error;
    }
    return { status, stdout, stderr };
  }
}

/**
 * `path` as one word of a shell, written apart from the CLI's own quoting: between single
 * quotes, each quote of it closed, escaped and opened again (every path of these tests holds
 * characters a shell would read).
 */
function quoted(path: string): string {
  return `'${path.replaceAll("'", "'\\''")}'`;
}

/** The commands the hints of `text` name, in order. */
function hints(text: string): string[] {
  return [...text.matchAll(/\(see: (?<command>[^)]+)\)$/gmu)].map((hint) => hint.groups?.["command"] ?? "");
}

/** Commits `text` as the board of the scratch repository. */
function commitBoard(text: string): void {
  writeFileSync(join(root, "board.json"), text);
  const git = (args: string): void => {
    expect(shell(`cd "$(git rev-parse --show-toplevel)" && git -c user.name=hints -c user.email=hints@example.invalid ${args}`).status).toBe(0);
  };
  git("add board.json");
  git("commit -q -m board");
}

beforeEach(() => {
  // Its real path, as git names it (the system's temporary folder may be a link).
  root = realpathSync(mkdtempSync(join(tmpdir(), "roadmap-it's \"here\" $HOME `id` !!-")));
  subdirectory = join(root, "sub", "it's here");
  mkdirSync(subdirectory, { recursive: true });
  // The workspace's root, its own script, and the roadmap's package linked in its place.
  expect(ROOT_SCRIPT).toBe("node apps/roadmap/src/cli/bin.ts");
  writeFileSync(join(root, MANIFEST), `${JSON.stringify({ name: "hints", private: true, scripts: { roadmap: ROOT_SCRIPT } })}\n`);
  writeFileSync(join(root, "pnpm-workspace.yaml"), "packages: []\n");
  mkdirSync(join(root, "apps"));
  symlinkSync(PACKAGE, join(root, "apps", "roadmap"));
  mkdirSync(join(root, ".config"));
  writeFileSync(join(root, ".gitignore"), "apps/\n.config/\n");
  // At the root, two levels above the subdirectory every command runs from.
  expect(shell("git init -q ../..").status).toBe(0);
});

afterEach(() => {
  rmSync(root, { recursive: true, force: true });
});

describe("the roadmap CLI's hints, followed from a subdirectory", () => {
  // The positive control of every test here: `pnpm -w` finds the scratch repository's root,
  // never the workspace that runs the tests, whose root script prints the same lines for the
  // same ROADMAP_FILE, so that a run of the wrong root's script would pass unseen. pnpm 10.18.3
  // exports no variable that names a workspace to the scripts it runs (seen on macOS,
  // 2026-12-10); this test holds it for the pnpm that runs.
  it("runs the scratch repository's root, in the environment every hint runs in", () => {
    expect(shell("pnpm -s -w exec pwd -P")).toStrictEqual({ status: 0, stdout: `${root}\n`, stderr: "" });
  });

  it("keeps a usage error's exit through the root's script, and its hint prints the usage", () => {
    commitBoard(serializeBoard(GAPPED));
    const refused = shell("pnpm -s -w roadmap frobnicate");
    expect([refused.status, refused.stderr]).toStrictEqual([2, "error: unknown command: frobnicate (see: pnpm -w roadmap help)\n"]);
    expect(hints(refused.stderr)).toStrictEqual(["pnpm -w roadmap help"]);
    // Without -s, as a user types it: pnpm adds its own lines, and keeps the status.
    const typed = shell("pnpm -w roadmap frobnicate");
    expect(typed.status).toBe(2);
    expect(typed.stderr).toContain("error: unknown command: frobnicate (see: pnpm -w roadmap help)\n");
    const usage = shell("pnpm -w roadmap help");
    expect(usage.status).toBe(0);
    expect(usage.stdout).toContain("usage: roadmap <command> [options]\n");
  });

  it("shows the card a gap names, through the command its line gives", () => {
    commitBoard(serializeBoard(GAPPED));
    const validated = shell("pnpm -s -w roadmap validate");
    expect([validated.status, validated.stdout]).toStrictEqual([1, "#1: no step is in blocks 1 and 2, below its highest block (see: pnpm -w roadmap show 1)\n"]);
    expect(hints(validated.stdout)).toStrictEqual(["pnpm -w roadmap show 1"]);
    const shown = shell("pnpm -w roadmap show 1");
    expect(shown.status).toBe(0);
    expect(shown.stdout).toContain("#1  doing  Gapped  steps 0 of 1\n");
  });

  /** JSON.parse's own message for `text`, which V8 words: read from it, never retyped. */
  function syntaxMessage(text: string): string {
    try {
      JSON.parse(text);
    } catch (error: unknown) {
      return error instanceof SyntaxError ? error.message : "";
    }
    return "";
  }

  /** Runs git in the scratch repository's root, as the tests set it up, and expects it to succeed. */
  function git(args: string): void {
    expect(shell(`cd "$(git rev-parse --show-toplevel)" && git ${args}`).status).toBe(0);
  }

  /** Whether the index and the work tree hold the board as the last commit does. */
  function clean(): boolean {
    return shell(`cd "$(git rev-parse --show-toplevel)" && git diff --quiet HEAD -- board.json`).status === 0 && shell(`cd "$(git rev-parse --show-toplevel)" && git diff --cached --quiet -- board.json`).status === 0;
  }

  /** Each damage a restore mends: how it is made (then staged), and the reason the CLI gives, its file named as `ROADMAP_FILE` names it. */
  const RESTORED: readonly (readonly [string, (file: string) => void, (named: string) => string])[] = [
    ["emptied", (file) => {
      writeFileSync(file, "");
    }, (named) => `invalid ${named}: the file is empty`],
    ["rewritten on one line", (file) => {
      writeFileSync(file, `${JSON.stringify(JSON.parse(serializeBoard(PLAIN)))}\n`);
    }, (named) => `invalid ${named}: not as the roadmap CLI writes it, from line 1`],
    ["a byte that is no UTF-8", (file) => {
      writeFileSync(file, Buffer.concat([Buffer.from(serializeBoard(PLAIN).slice(0, 20)), Buffer.from([0xff])]));
    }, (named) => `invalid ${named}: not UTF-8 text`],
    ["opened with a byte order mark", (file) => {
      writeFileSync(file, `\u{feff}${serializeBoard(PLAIN)}`);
    }, (named) => `invalid ${named}: it opens with a byte order mark, which the roadmap CLI never writes`],
    ["cut short, no longer JSON", (file) => {
      writeFileSync(file, "{");
    }, (named) => `invalid ${named}: not JSON: ${syntaxMessage("{")}`],
    ["an invalid board", (file) => {
      writeFileSync(file, "{}\n");
    }, (named) => `invalid ${named}: board: expected fields cards, nextId, title, version, got `],
    ["removed", (file) => {
      rmSync(file);
    }, (named) => `cannot read ${named}: ENOENT`],
  ];

  it.each(RESTORED)("restores a board %s, staged, through the one command its error gives, keeping an untracked file", (_kind, damage, reason) => {
    const written = serializeBoard(PLAIN);
    commitBoard(written);
    const file = join(root, "board.json");
    damage(file);
    git("add -A -- board.json");
    expect(clean()).toBe(false);
    writeFileSync(join(root, "notes.txt"), "kept\n");
    const refused = shell("pnpm -s -w roadmap validate");
    const restore = `git checkout HEAD -- ${quoted(file)}`;
    expect([refused.status, refused.stdout, refused.stderr]).toStrictEqual([1, "", `error: ${reason(file)} (see: ${restore})\n`]);
    expect(hints(refused.stderr)).toStrictEqual([restore]);
    expect(shell(restore).status).toBe(0);
    expect([readFileSync(file, "utf8"), clean(), readFileSync(join(root, "notes.txt"), "utf8")]).toStrictEqual([written, true, "kept\n"]);
    expect(shell("pnpm -s -w roadmap validate")).toStrictEqual({ status: 0, stdout: "valid board: 1 card(s)\n", stderr: "" });
  });

  it("restores the board a relative ROADMAP_FILE names from the root, its line naming it as given, its hint absolute", () => {
    const written = serializeBoard(PLAIN);
    commitBoard(written);
    writeFileSync(join(root, "board.json"), "");
    git("add -- board.json");
    // pnpm -w runs the root's script at the root, where the relative name is read.
    const refused = shell("pnpm -s -w roadmap validate", "board.json");
    const restore = `git checkout HEAD -- ${quoted(join(root, "board.json"))}`;
    expect([refused.status, refused.stderr]).toStrictEqual([1, `error: invalid board.json: the file is empty (see: ${restore})\n`]);
    expect(hints(refused.stderr)).toStrictEqual([restore]);
    expect(shell(restore).status).toBe(0);
    expect([readFileSync(join(root, "board.json"), "utf8"), clean()]).toStrictEqual([written, true]);
  });

  it("restores the board through its hint in an interactive shell, which expands history on ! between double quotes", () => {
    const written = serializeBoard(PLAIN);
    commitBoard(written);
    writeFileSync(join(root, "board.json"), "");
    git("add -- board.json");
    const [restore = ""] = hints(shell("pnpm -s -w roadmap validate").stderr);
    // The root's path holds "!!", which an interactive bash replaces with its last command outside single quotes.
    expect(root).toContain("!!");
    writeFileSync(join(root, ".config", "typed"), `true\n${restore}\n`);
    const typed = shell('bash --norc --noprofile -i < "$TYPED"', join(root, "board.json"), { TYPED: join(root, ".config", "typed") });
    expect(typed.status).toBe(0);
    expect([readFileSync(join(root, "board.json"), "utf8"), clean()]).toStrictEqual([written, true]);
  });

  it("asks for a directory in the board's place to be moved away, then for the restore, each hint followed", () => {
    const written = serializeBoard(PLAIN);
    commitBoard(written);
    const file = join(root, "board.json");
    rmSync(file);
    mkdirSync(file);
    git("add -A -- board.json");
    const refused = shell("pnpm -s -w roadmap validate");
    expect([refused.status, refused.stderr]).toStrictEqual([
      1,
      `error: cannot read ${file}: EISDIR: a directory stands in its place: move it away, then check again (see: pnpm -w roadmap validate)\n`,
    ]);
    expect(hints(refused.stderr)).toStrictEqual(["pnpm -w roadmap validate"]);
    // Moved away, as the line asks: its hint now finds the board missing, and gives the restore.
    renameSync(file, join(root, "moved"));
    const missing = shell("pnpm -w roadmap validate");
    const restore = `git checkout HEAD -- ${quoted(file)}`;
    expect(missing.status).toBe(1);
    expect(missing.stderr).toContain(`error: cannot read ${file}: ENOENT (see: ${restore})\n`);
    expect(hints(missing.stderr)).toContain(restore);
    expect(shell(restore).status).toBe(0);
    expect([readFileSync(file, "utf8"), clean()]).toStrictEqual([written, true]);
  });

  it("asks for a merge's conflict to be resolved, never restored, which would lose a side, then checks again", () => {
    const written = serializeBoard(PLAIN);
    commitBoard(written);
    const file = join(root, "board.json");
    const lines = written.split("\n");
    writeFileSync(file, ["<<<<<<< HEAD", ...lines, "=======", ...lines, ">>>>>>> other", ""].join("\n"));
    git("add -- board.json");
    const refused = shell("pnpm -s -w roadmap validate");
    expect([refused.status, refused.stderr]).toStrictEqual([
      1,
      `error: invalid ${file}: it holds a merge's conflict markers, from line 1: resolve the conflict, then check again (see: pnpm -w roadmap validate)\n`,
    ]);
    expect(hints(refused.stderr)).toStrictEqual(["pnpm -w roadmap validate"]);
    // Resolved, as the line asks: one side kept.
    writeFileSync(file, written);
    expect(shell("pnpm -w roadmap validate").status).toBe(0);
  });
});
