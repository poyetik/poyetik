import { firstUnsafe } from "@poyetik/config/one-line";
import { resolve } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { parseBoard, serializeBoard, type Board } from "../src/lib/board.ts";
import { TIME_ZONES, offsetOf } from "./matrix.ts";
import { failure } from "../src/lib/failure.ts";
import { HELP, exitAfterStreamFailure, guardStreams, localDate, run, type ErrorSource, type Io, UsageError } from "../src/cli/cli.ts";

/** An empty board titled "Project", as a board file holds one. */
const EMPTY: Board = { version: 1, title: "Project", nextId: 1, cards: [] };

/** The words of the error `call` throws, read from the runtime. */
function thrown(call: () => unknown): string {
  try {
    call();
  } catch (error) {
    return String(error);
  }
  return "nothing thrown";
}

/**
 * The restore hint of `file`, its path absolute (from where the tests run) as one word of a
 * shell, written apart from the CLI's quoting: as it is when it holds only `[A-Za-z0-9_./-]`,
 * else between single quotes, each quote closed, escaped and opened again.
 */
function restoreOf(file: string): string {
  const path = resolve(file);
  return ` (see: git checkout HEAD -- ${/^[A-Za-z0-9_./-]+$/u.test(path) ? path : `'${path.replaceAll("'", "'\\''")}'`})`;
}

/** The hint of a damage the user mends by hand, then checks again. */
const CHECK_AGAIN = "then check again (see: pnpm -w roadmap validate)";

/** Today's date as the fake clock gives it. */
const DAY = "2026-11-07";

/** An in-memory `Io`: the board file held as text, the lines printed on each stream, and a count of writes, to check that failed commands write nothing. */
interface Fake {
  /** The `Io` the CLI runs with. */
  readonly io: Io;
  /** Every line printed on stdout, in order. */
  readonly out: string[];
  /** Every line printed on stderr, in order. */
  readonly err: string[];
  /** The current text of the board file: what the next read returns, what the last write left. */
  file: string;
  /** Number of writes of the board file so far. */
  writes: number;
}

/** Builds a fake `Io` whose board file holds `initial` (an empty board by default) and whose clock always says `DAY`. */
function fake(initial: string = serializeBoard(EMPTY)): Fake {
  const state: Fake = {
    out: [],
    err: [],
    file: initial,
    writes: 0,
    io: {
      file: "board.json",
      read: () => new TextEncoder().encode(state.file),
      write: (text) => {
        state.file = text;
        state.writes += 1;
      },
      out: (line) => state.out.push(line),
      err: (line) => state.err.push(line),
      today: () => DAY,
    },
  };
  return state;
}

/** Parses the board file currently held by the fake. */
function boardOf(cli: Fake): Board {
  return parseBoard(JSON.parse(cli.file));
}

/** Builds a fake holding two cards: #1 Engine (doing, milestone M1, with a description) and #2 Editor (later); output and write count are reset so tests see only their own command. */
function seeded(): Fake {
  const cli = fake();
  expect(run(["add", "Engine", "--column", "doing", "--milestone", "M1", "--desc", "The core"], cli.io)).toBe(0);
  expect(run(["add", "Editor"], cli.io)).toBe(0);
  cli.out.length = 0;
  cli.writes = 0;
  return cli;
}

describe("localDate", () => {
  const zone = process.env.TZ;

  afterEach(() => {
    if (zone === undefined) {
      delete process.env.TZ;
    } else {
      process.env.TZ = zone;
    }
  });

  // Node reads TZ again when it is assigned, in a process's main thread only: the tests run in forked
  // processes (Vitest's default, and the pool stryker.config.json sets). Each case asserts that its zone
  // took effect, so a run where it did not fails instead of passing at the machine's zone.
  it.each(TIME_ZONES)("formats the local day with zero padding in %s, early and late in the day", (timeZone) => {
    process.env.TZ = timeZone;
    expect(new Date(2026, 0, 5, 0, 30).getTimezoneOffset()).toBe(offsetOf(timeZone));
    expect(localDate(new Date(2026, 0, 5, 0, 30))).toBe("2026-01-05");
    expect(localDate(new Date(2026, 0, 5, 23, 30))).toBe("2026-01-05");
    expect(localDate(new Date(2026, 10, 17, 23, 59))).toBe("2026-11-17");
  });
});

describe("help", () => {
  it("prints help when asked", () => {
    const cli = fake();
    expect(run(["help"], cli.io)).toBe(0);
    expect(cli.out).toEqual([HELP]);
    expect(cli.err).toEqual([]);
  });

  it("refuses an empty command line as a usage error, printing no help", () => {
    const cli = fake();
    expect(run([], cli.io)).toBe(2);
    expect(cli.out).toEqual([]);
    expect(cli.err).toEqual(["error: expected a command (see: pnpm -w roadmap help)"]);
  });

  it("starts with its usage line, worded as every tool of the repository words it", () => {
    expect(HELP.split("\n")[0]).toBe("usage: roadmap <command> [options]");
  });

  it("prints its usage, one line per command and step action, as written, set apart by blank lines", () => {
    expect(HELP.split("\n").slice(0, 18)).toStrictEqual([
      "usage: roadmap <command> [options]",
      "",
      "  list [--column <col>]                                       List cards (ids: 12 or #12)",
      "  show <id>                                                   Show a card",
      "  add <title> [--desc <t>] [--column <col>] [--milestone <m>] Add a card",
      "  move <id> <col> [--position <n>]                            Move a card (position within the column, 1 = top; default: the end)",
      "  edit <id> [--title <t>] [--desc <t>] [--milestone <m>]      Change a card's fields",
      "  rm <id>                                                     Remove a card",
      "  title <text>                                                Set the board title (the page heading)",
      "  validate                                                    Check board.json",
      "  help                                                        Show this help",
      "  step add <id> <title>                                       Add a step at the end",
      "  step done <id> [n]                                          Mark step n done (default: the step in progress)",
      "  step undo <id> <n>                                          Mark step n not done",
      "  step edit <id> <n> <title>                                  Rename step n",
      "  step rm <id> <n>                                            Remove step n",
      "  step block <id> <n> <block|none>                            Put step n in a review block (a number from 1), or in none",
      "",
    ]);
    expect(HELP).toContain("Positions and steps count from 1, in the order `show` and `list` print them.");
  });

  it("lists every command and column", () => {
    for (const word of ["list", "show", "add", "move", "edit", "rm", "title", "validate", "help"]) {
      expect(HELP).toContain(`  ${word}`);
    }
    for (const action of ["add", "done", "undo", "edit", "rm", "block"]) {
      expect(HELP).toContain(`  step ${action} <id>`);
    }
    expect(HELP).toContain(
      "Steps: in a card of the doing column, the first step not done of the lowest open block, else the first not done in no block, is in progress.",
    );
    expect(HELP).toContain(
      "Blocks: a block ends with a deep review, its decided fixes, and a pull request whose full check is green; it is done when all its steps are.",
    );
    expect(HELP).toContain("Columns: later (Later), next (Next), doing (In progress), done (Done)");
  });
});

describe("add", () => {
  it("adds a card, writes the file and confirms", () => {
    const cli = fake();
    expect(run(["add", "Engine", "--column", "doing", "--milestone", "M1", "--desc", "The core"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["added: #1  doing  Engine [M1]"]);
    expect(boardOf(cli).cards).toEqual([
      { id: 1, title: "Engine", description: "The core", column: "doing", milestone: "M1", createdAt: DAY, updatedAt: DAY, steps: [] },
    ]);
    expect(cli.file.endsWith("}\n")).toBe(true);
  });

  it("defaults to later and prints no empty milestone", () => {
    const cli = fake();
    expect(run(["add", "Editor"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["added: #1  later  Editor"]);
  });

  it("rejects zero or several titles without writing", () => {
    for (const args of [["add"], ["add", "a", "b"]]) {
      const cli = fake();
      expect(run(args, cli.io)).toBe(2);
      expect(cli.err).toEqual(["error: expected exactly one argument: title (see: pnpm -w roadmap help)"]);
      expect(cli.writes).toBe(0);
    }
  });

  it("rejects an unknown column", () => {
    const cli = fake();
    expect(run(["add", "T", "--column", "todo"], cli.io)).toBe(2);
    expect(cli.err).toEqual(["error: unknown column: todo (expected: later, next, doing, done) (see: pnpm -w roadmap help)"]);
  });
});

describe("list", () => {
  it("lists all cards or those of one column", () => {
    const cli = seeded();
    expect(run(["list"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["#1  doing  Engine [M1]", "#2  later  Editor"]);
    cli.out.length = 0;
    expect(run(["list", "--column", "later"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["#2  later  Editor"]);
    expect(cli.writes).toBe(0);
  });

  it("reports an empty list", () => {
    const cli = seeded();
    expect(run(["list", "--column", "done"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["(no cards)"]);
  });

  it("rejects an unknown column", () => {
    const cli = seeded();
    expect(run(["list", "--column", "x"], cli.io)).toBe(2);
    expect(cli.err).toEqual(["error: unknown column: x (expected: later, next, doing, done) (see: pnpm -w roadmap help)"]);
  });
});

describe("show", () => {
  it("shows a card with its description and dates", () => {
    const cli = seeded();
    expect(run(["show", "#1"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["#1  doing  Engine [M1]", "The core", `created ${DAY}, updated ${DAY}`]);
  });

  it("prints no empty description", () => {
    const cli = seeded();
    expect(run(["show", "#2"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["#2  later  Editor", `created ${DAY}, updated ${DAY}`]);
  });

  it("rejects an invalid id", () => {
    for (const command of ["show", "edit", "rm"]) {
      const cli = seeded();
      expect(run([command, "abc", "--title", "x"].slice(0, command === "edit" ? 4 : 2), cli.io)).toBe(2);
      expect(cli.err).toEqual(["error: invalid id: abc (see: pnpm -w roadmap help)"]);
      expect(cli.writes).toBe(0);
    }
    const moved = seeded();
    expect(run(["move", "R-1", "done"], moved.io)).toBe(2);
    expect(moved.err).toEqual(["error: invalid id: R-1 (see: pnpm -w roadmap help)"]);
  });

  it("rejects an unknown card or a missing id", () => {
    const cli = seeded();
    expect(run(["show", "#9"], cli.io)).toBe(1);
    expect(run(["show"], cli.io)).toBe(2);
    expect(cli.err).toEqual(["error: card not found: #9", "error: expected exactly one argument: id (see: pnpm -w roadmap help)"]);
  });
});

describe("move", () => {
  it("moves a card to a position", () => {
    const cli = seeded();
    // Position 1 is the top: the first card `list --column doing` prints.
    expect(run(["move", "2", "doing", "--position", "1"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["moved: #2 → doing"]);
    expect(boardOf(cli).cards.map((card) => `${String(card.id)}:${card.column}`)).toEqual(["2:doing", "1:doing"]);
    expect(cli.writes).toBe(1);
  });

  it("moves to the end of the column without a position", () => {
    const cli = seeded();
    expect(run(["move", "1", "done"], cli.io)).toBe(0);
    expect(boardOf(cli).cards.map((card) => `${String(card.id)}:${card.column}`)).toEqual(["2:later", "1:done"]);
  });

  it("rejects missing or extra arguments", () => {
    for (const args of [["move"], ["move", "1"], ["move", "1", "done", "x"]]) {
      const cli = seeded();
      expect(run(args, cli.io)).toBe(2);
      expect(cli.err).toEqual(["error: expected: move <id> <col> [--position <n>] (see: pnpm -w roadmap help)"]);
      expect(cli.writes).toBe(0);
    }
  });

  it("rejects an unknown column", () => {
    const cli = seeded();
    expect(run(["move", "1", "x"], cli.io)).toBe(2);
    expect(cli.err).toEqual(["error: unknown column: x (expected: later, next, doing, done) (see: pnpm -w roadmap help)"]);
  });

  it.each(["1 ", "12 "])("rejects a position followed by a blank, which Number reads as the number: %j", (position) => {
    expect(Number(position)).toBe(Number.parseInt(position, 10));
    const cli = seeded();
    expect(run(["move", "1", "done", `--position=${position}`], cli.io)).toBe(2);
    expect(cli.err).toEqual([`error: invalid position: ${position} (see: pnpm -w roadmap help)`]);
  });

  it.each(["0", "007", "01", "-1", "1a", "a1", "", "1.5", " 1", "9007199254740992", "100000000000000000000"])("rejects a position that is not a whole number from 1 without leading zeros: %j", (position) => {
    const cli = seeded();
    expect(run(["move", "1", "done", `--position=${position}`], cli.io)).toBe(2);
    expect(cli.err).toEqual([`error: invalid position: ${position} (see: pnpm -w roadmap help)`]);
  });

  it("accepts multi-digit positions, then bounds them", () => {
    const cli = seeded();
    expect(run(["move", "1", "done", "--position", "10"], cli.io)).toBe(1);
    expect(cli.err).toEqual(["error: invalid position: 10 (1 to 1)"]);
  });
});

describe("edit", () => {
  it("edits the given fields", () => {
    const cli = seeded();
    expect(run(["edit", "#2", "--title", "Web editor", "--desc", "Patching", "--milestone", "M2"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["edited: #2"]);
    expect(boardOf(cli).cards[1]).toMatchObject({ title: "Web editor", description: "Patching", milestone: "M2" });
  });

  it("rejects an empty edit", () => {
    const cli = seeded();
    expect(run(["edit", "#2"], cli.io)).toBe(1);
    expect(cli.err).toEqual(["error: nothing to edit"]);
    expect(cli.writes).toBe(0);
  });

  it("rejects a missing id", () => {
    const cli = seeded();
    expect(run(["edit", "--title", "x"], cli.io)).toBe(2);
    expect(cli.err).toEqual(["error: expected exactly one argument: id (see: pnpm -w roadmap help)"]);
  });
});

describe("rm", () => {
  it("removes a card", () => {
    const cli = seeded();
    expect(run(["rm", "1"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["removed: #1"]);
    expect(boardOf(cli).cards.map((card) => card.id)).toEqual([2]);
  });

  it("rejects an unknown card", () => {
    const cli = seeded();
    expect(run(["rm", "9"], cli.io)).toBe(1);
    expect(cli.err).toEqual(["error: card not found: #9"]);
  });

  it("rejects a missing id", () => {
    const cli = seeded();
    expect(run(["rm"], cli.io)).toBe(2);
    expect(cli.err).toEqual(["error: expected exactly one argument: id (see: pnpm -w roadmap help)"]);
  });
});

describe("title", () => {
  it("sets the board title, trimmed, and confirms", () => {
    const cli = seeded();
    expect(run(["title", "  Poyetik "], cli.io)).toBe(0);
    expect(cli.out).toEqual(["title: Poyetik"]);
    expect(boardOf(cli)).toMatchObject({ title: "Poyetik", nextId: 3 });
    expect(boardOf(cli).cards.map((card) => card.id)).toEqual([1, 2]);
    expect(cli.writes).toBe(1);
  });

  it("rejects an empty title without writing", () => {
    const cli = seeded();
    expect(run(["title", "  "], cli.io)).toBe(1);
    expect(cli.err).toEqual(["error: title must be a non-empty string"]);
    expect(cli.writes).toBe(0);
  });

  it("rejects zero or several titles", () => {
    for (const args of [["title"], ["title", "a", "b"]]) {
      const cli = seeded();
      expect(run(args, cli.io)).toBe(2);
      expect(cli.err).toEqual(["error: expected exactly one argument: title (see: pnpm -w roadmap help)"]);
      expect(cli.writes).toBe(0);
    }
  });
});

describe("validate", () => {
  it("confirms a valid board", () => {
    const cli = seeded();
    expect(run(["validate"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["valid board: 2 card(s)"]);
    expect(cli.writes).toBe(0);
  });

  it("reports text that is not JSON as such, with the command that restores it", () => {
    // Blank, so that the parser reaches its end: an empty file is refused as empty instead.
    const cli = fake(" ");
    expect(run(["validate"], cli.io)).toBe(1);
    expect(cli.err).toEqual([`error: invalid board.json: not JSON: Unexpected end of JSON input${restoreOf("board.json")}`]);
  });

  /** A system error as Node reports it: its message, and its stable code. */
  function systemError(code: string): Error {
    return Object.assign(new Error(`${code}: as the system says it`), { code });
  }

  it.each([
    ["missing", systemError("ENOENT"), `cannot read board.json: ENOENT${restoreOf("board.json")}`],
    ["a directory in its place", systemError("EISDIR"), `cannot read board.json: EISDIR: a directory stands in its place: move it away, ${CHECK_AGAIN}`],
    ["denied", systemError("EACCES"), `cannot read board.json: EACCES: make it readable, ${CHECK_AGAIN}`],
    ["not permitted", systemError("EPERM"), `cannot read board.json: EPERM: make it readable, ${CHECK_AGAIN}`],
    ["a disk's failure, which no command mends", systemError("EIO"), "cannot read board.json: EIO"],
    ["an error without a code", new Error("disk missing"), "cannot read board.json: disk missing"],
    ["a code that is no string", Object.assign(new Error("odd"), { code: 2 }), "cannot read board.json: odd"],
    ["a code named like a member of every object", systemError("constructor"), "cannot read board.json: constructor"],
  ])("gives a read that fails, %s, the remedy of its kind", (_kind, error, line) => {
    const cli = fake();
    const io: Io = {
      ...cli.io,
      read: () => {
        throw error;
      },
    };
    expect(run(["add", "Engine"], io)).toBe(1);
    expect([cli.err, cli.out, cli.writes]).toStrictEqual([[`error: ${line}`], [], 0]);
  });

  it.each([
    ["at the start", ["<<<<<<< HEAD", serializeBoard(EMPTY), "=======", serializeBoard(EMPTY), ">>>>>>> other", ""].join("\n"), 1],
    ["after a line, with a merge base", [serializeBoard(EMPTY).slice(0, 2), "||||||| base", "=======", ">>>>>>>", ""].join("\n"), 3],
    ["alone, the separator", ['{"a":', "=======", "1}"].join("\n"), 2],
  ])("asks for a merge's conflict to be resolved, never restored, which would lose a side: markers %s", (_where, text, line) => {
    const cli = fake(text);
    expect(run(["validate"], cli.io)).toBe(1);
    expect(cli.err).toEqual([`error: invalid board.json: it holds a merge's conflict markers, from line ${String(line)}: resolve the conflict, ${CHECK_AGAIN}`]);
  });

  it.each([
    ["seven characters then text", "<<<<<<<HEAD"],
    ["six characters", "<<<<<< HEAD"],
    ["six '=' alone", "======"],
    ["six '|' then a space", "|||||| base"],
    ["six '>' then a space", ">>>>>> other"],
    ["one '>' then a space", "> other"],
    ["indented", " ======="],
    ["inside a line", '{"a": "=======" '],
  ])("reads no conflict in a line not marked as a merge marks it, %s: not JSON, restored", (_kind, text) => {
    const cli = fake(text);
    expect(run(["validate"], cli.io)).toBe(1);
    expect(cli.err[0]).toMatch(/^error: invalid board\.json: not JSON: /u);
    expect(cli.err[0]?.endsWith(restoreOf("board.json"))).toBe(true);
  });

  it("reports every gap in a card's block numbers, one per line, and fails", () => {
    const cli = seeded();
    expect(run(["step", "add", "1", "A"], cli.io)).toBe(0);
    expect(run(["step", "add", "1", "B"], cli.io)).toBe(0);
    expect(run(["step", "block", "1", "1", "1"], cli.io)).toBe(0);
    // A step command that leaves no gap says none.
    expect(cli.out.filter((line) => line.includes("below its highest block"))).toEqual([]);
    cli.out.length = 0;
    // The command that leaves a gap says it at once, after the card, and succeeds.
    expect(run(["step", "block", "1", "2", "4"], cli.io)).toBe(0);
    expect(cli.out.at(-1)).toBe("#1: no step is in blocks 2 and 3, below its highest block (see: pnpm -w roadmap show 1)");
    expect(cli.out.filter((line) => line.includes("below its highest block"))).toHaveLength(1);
    // Its hint, followed, shows the steps and their blocks.
    cli.out.length = 0;
    expect(run(["show", "1"], cli.io)).toBe(0);
    expect(cli.out).toContain("  2. B  (block 4)");
    cli.out.length = 0;
    cli.writes = 0;
    expect(run(["validate"], cli.io)).toBe(1);
    expect(cli.out).toEqual(["#1: no step is in blocks 2 and 3, below its highest block (see: pnpm -w roadmap show 1)"]);
    expect(cli.err).toEqual(["error: 1 gap(s) in the review blocks of board.json, listed above"]);
    expect(cli.writes).toBe(0);
    cli.out.length = 0;
    expect(run(["step", "block", "1", "2", "2"], cli.io)).toBe(0);
    expect(cli.out.filter((line) => line.includes("below its highest block"))).toEqual([]);
    cli.out.length = 0;
    expect(run(["validate"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["valid board: 2 card(s)"]);
  });

  it("reports the gaps of every card by its number, whatever its place on the board", () => {
    const cli = seeded();
    expect(run(["rm", "1"], cli.io)).toBe(0);
    expect(run(["add", "Player"], cli.io)).toBe(0);
    for (const id of ["2", "3"]) {
      expect(run(["step", "add", id, "A"], cli.io)).toBe(0);
      expect(run(["step", "block", id, "1", "3"], cli.io)).toBe(0);
    }
    expect(run(["step", "add", "3", "B"], cli.io)).toBe(0);
    cli.out.length = 0;
    // A step command leaving two gaps says both, in order, after the card.
    expect(run(["step", "block", "3", "2", "6"], cli.io)).toBe(0);
    expect(cli.out.slice(-2)).toEqual([
      "#3: no step is in blocks 1 and 2, below its highest block (see: pnpm -w roadmap show 3)",
      "#3: no step is in blocks 4 and 5, below its highest block (see: pnpm -w roadmap show 3)",
    ]);
    expect(cli.out.filter((line) => line.includes("below its highest block"))).toHaveLength(2);
    cli.out.length = 0;
    cli.writes = 0;
    expect(run(["validate"], cli.io)).toBe(1);
    expect(cli.out).toEqual([
      "#2: no step is in blocks 1 and 2, below its highest block (see: pnpm -w roadmap show 2)",
      "#3: no step is in blocks 1 and 2, below its highest block (see: pnpm -w roadmap show 3)",
      "#3: no step is in blocks 4 and 5, below its highest block (see: pnpm -w roadmap show 3)",
    ]);
    expect(cli.err).toEqual(["error: 3 gap(s) in the review blocks of board.json, listed above"]);
    expect(cli.writes).toBe(0);
    // Each hint, followed, shows its card's steps and their blocks.
    const hinted = new Map([
      ["2", ["  1. A  (block 3)"]],
      ["3", ["  1. A  (block 3)", "  2. B  (block 6)"]],
    ]);
    for (const [id, steps] of hinted) {
      cli.out.length = 0;
      expect(run(["show", id], cli.io)).toBe(0);
      expect(cli.out.filter((line) => line.startsWith("  1. ") || line.startsWith("  2. "))).toEqual(steps);
    }
  });

  it("says after the card each gap a step command leaves or keeps, whatever the command", () => {
    const cli = seeded();
    for (const step of ["A", "B", "C"]) {
      expect(run(["step", "add", "1", step], cli.io)).toBe(0);
    }
    expect(run(["step", "block", "1", "1", "1"], cli.io)).toBe(0);
    expect(run(["step", "block", "1", "2", "2"], cli.io)).toBe(0);
    expect(run(["step", "block", "1", "3", "2"], cli.io)).toBe(0);
    const gap = "#1: no step is in block 1, below its highest block (see: pnpm -w roadmap show 1)";
    const gaps = (): string[] => cli.out.filter((line) => line.includes("below its highest block"));
    // The hint of a gap line, followed, shows the card's steps in their blocks, none in the block it names.
    const followed = (): void => {
      cli.out.length = 0;
      expect(run(["show", "1"], cli.io)).toBe(0);
      expect(cli.out.filter((line) => line.includes("(block 1)"))).toEqual([]);
      expect(cli.out.filter((line) => line.includes("(block 2)"))).toHaveLength(2);
    };
    // A step taken out of its block by none leaves a gap.
    cli.out.length = 0;
    expect(run(["step", "block", "1", "1", "none"], cli.io)).toBe(0);
    expect(cli.out.at(-1)).toBe(gap);
    expect(gaps()).toEqual([gap]);
    followed();
    // A command that changes a card with a gap says it again.
    for (const command of [
      ["step", "done", "1", "2"],
      ["step", "undo", "1", "2"],
      ["step", "edit", "1", "3", "D"],
      ["step", "add", "1", "E"],
    ]) {
      cli.out.length = 0;
      expect(run(command, cli.io)).toBe(0);
      expect(cli.out.at(-1)).toBe(gap);
      expect(gaps()).toEqual([gap]);
      followed();
    }
    // Closed, it is said no more.
    cli.out.length = 0;
    expect(run(["step", "block", "1", "1", "1"], cli.io)).toBe(0);
    expect(gaps()).toEqual([]);
    // A step removed with its block leaves a gap.
    cli.out.length = 0;
    expect(run(["step", "rm", "1", "1"], cli.io)).toBe(0);
    expect(cli.out.at(-1)).toBe(gap);
    expect(gaps()).toEqual([gap]);
    followed();
  });

  it("reports a gap up to the largest block number in one line, and fails", () => {
    const cli = seeded();
    expect(run(["step", "add", "1", "A"], cli.io)).toBe(0);
    expect(run(["step", "block", "1", "1", "9007199254740991"], cli.io)).toBe(0);
    cli.out.length = 0;
    cli.writes = 0;
    expect(run(["validate"], cli.io)).toBe(1);
    expect(cli.out).toEqual(["#1: no step is in blocks 1 to 9007199254740990, below its highest block (see: pnpm -w roadmap show 1)"]);
    expect(cli.err).toEqual(["error: 1 gap(s) in the review blocks of board.json, listed above"]);
    expect(cli.writes).toBe(0);
    // Its hint, followed, shows the step in the largest block.
    cli.out.length = 0;
    expect(run(["show", "1"], cli.io)).toBe(0);
    expect(cli.out.filter((line) => line.startsWith("  1. "))).toEqual(["  1. A  (block 9007199254740991)  [In progress]"]);
  });

  it("reports an invalid board, naming its file", () => {
    const cli = fake('{"version": 2}');
    expect(run(["validate"], cli.io)).toBe(1);
    expect(cli.err).toEqual([`error: invalid board.json: board: expected fields cards, nextId, title, version, got version${restoreOf("board.json")}`]);
  });

  it("refuses a board no command wrote, changing nothing, with the command that restores it", () => {
    // A valid board, written 1.0 where the CLI writes 1.
    const text = serializeBoard(EMPTY).replace('"version": 1', '"version": 1.0');
    for (const args of [["validate"], ["add", "Engine"], ["title", "Other"]]) {
      const cli = fake(text);
      expect(run(args, cli.io)).toBe(1);
      expect(cli.err).toEqual([`error: invalid board.json: not as the roadmap CLI writes it, from line 2${restoreOf("board.json")}`]);
      expect([cli.file, cli.writes]).toStrictEqual([text, 0]);
    }
  });

  it("refuses an emptied board file as empty, with the command that restores it", () => {
    const cli = fake("");
    expect(run(["list"], cli.io)).toBe(1);
    expect(cli.err).toEqual([`error: invalid board.json: the file is empty${restoreOf("board.json")}`]);
    expect(cli.out).toEqual([]);
  });

  it.each([
    ["/work/plain_1-2.x/board.json", "/work/plain_1-2.x/board.json"],
    ["/work/it's here/board.json", "'/work/it'\\''s here/board.json'"],
    ['/work/a "b"/board.json', `'/work/a "b"/board.json'`],
    ["/work/$HOME/board.json", "'/work/$HOME/board.json'"],
    ["/work/`id`/board.json", "'/work/`id`/board.json'"],
    ["/work/a\\b/board.json", "'/work/a\\b/board.json'"],
    ["/work/x!!/board.json", "'/work/x!!/board.json'"],
  ])("quotes the file to restore as one word of a shell, between single quotes, which even history expansion leaves alone: %j", (file, word) => {
    const cli = fake("");
    expect(run(["validate"], { ...cli.io, file })).toBe(1);
    expect(cli.err).toEqual([`error: invalid ${file}: the file is empty (see: git checkout HEAD -- ${word})`]);
  });

  it("gives no restore for a path a terminal would not show as written, which it escapes", () => {
    const cli = fake("");
    expect(run(["validate"], { ...cli.io, file: "/work/a\u001bb.json" })).toBe(1);
    expect(cli.err).toEqual(["error: invalid /work/a\\u{1b}b.json: the file is empty"]);
  });
});

describe("general errors", () => {
  it.each(["frobnicate", "toString", "constructor"])("rejects an unknown command: %s", (command) => {
    const cli = fake();
    expect(run([command], cli.io)).toBe(2);
    expect(cli.err).toEqual([`error: unknown command: ${command} (see: pnpm -w roadmap help)`]);
  });

  it("has no task command: steps are managed with step", () => {
    const cli = seeded();
    expect(run(["task", "add", "1", "Install"], cli.io)).toBe(2);
    expect(cli.err).toEqual(["error: unknown command: task (see: pnpm -w roadmap help)"]);
    expect(cli.writes).toBe(0);
    expect(HELP).not.toMatch(/\btask\b/);
  });

  it("rejects an unknown option", () => {
    const cli = fake();
    expect(run(["list", "--nope"], cli.io)).toBe(2);
    expect(cli.err).toHaveLength(1);
    expect(cli.err[0]).toMatch(/^error: .*--nope/);
  });

  it("rejects an option given without its value", () => {
    const cli = seeded();
    expect(run(["add", "T", "--desc"], cli.io)).toBe(2);
    expect(cli.err).toHaveLength(1);
    expect(cli.err[0]).toMatch(/^error: .*--desc.* \(see: pnpm -w roadmap help\)$/);
    expect(cli.writes).toBe(0);
  });

  it.each([
    [["help", "list"], "help"],
    [["list", "doing"], "list"],
    [["validate", "x"], "validate"],
  ])("rejects an argument to a command that takes none: %j", (args, command) => {
    const cli = seeded();
    expect(run(args, cli.io)).toBe(2);
    expect(cli.err).toEqual([`error: ${command} takes no argument, got: ${String(args[1])} (see: pnpm -w roadmap help)`]);
    expect(cli.out).toEqual([]);
  });

  it.each([
    [["help", "--column", "x"], "--column", "help"],
    [["list", "--title", "x"], "--title", "list"],
    [["show", "1", "--desc", "x"], "--desc", "show"],
    [["add", "T", "--position", "1"], "--position", "add"],
    [["move", "1", "done", "--column", "next"], "--column", "move"],
    [["edit", "1", "--column", "done"], "--column", "edit"],
    [["rm", "1", "--title", "x"], "--title", "rm"],
    [["title", "T", "--milestone", "x"], "--milestone", "title"],
    [["step", "add", "1", "S", "--title", "x"], "--title", "step"],
    [["validate", "--column", "done"], "--column", "validate"],
  ])("rejects an option that does not apply, without writing: %j", (args, option, command) => {
    const cli = seeded();
    expect(run(args, cli.io)).toBe(2);
    expect(cli.err).toEqual([`error: option ${option} does not apply to ${command} (see: pnpm -w roadmap help)`]);
    expect(cli.out).toEqual([]);
    expect(cli.writes).toBe(0);
  });

  it("accepts every option of each command", () => {
    const cli = seeded();
    expect(run(["list", "--column", "doing"], cli.io)).toBe(0);
    expect(run(["add", "T", "--desc", "d", "--column", "next", "--milestone", "M"], cli.io)).toBe(0);
    expect(run(["move", "3", "done", "--position", "1"], cli.io)).toBe(0);
    expect(run(["edit", "3", "--title", "U", "--desc", "e", "--milestone", "N"], cli.io)).toBe(0);
    expect(cli.err).toEqual([]);
  });

  it("takes a value starting with a dash after --, as the help says", () => {
    const cli = seeded();
    expect(run(["step", "add", "1", "--", "-leading"], cli.io)).toBe(0);
    expect(boardOf(cli).cards[0]?.steps).toEqual([{ title: "-leading", done: false }]);
    expect(HELP).toContain("roadmap step add 3 -- -title");
  });

  it("rethrows unexpected errors", () => {
    const cli = fake();
    const io: Io = {
      ...cli.io,
      today: () => {
        throw new RangeError("broken clock");
      },
    };
    expect(() => run(["add", "T"], io)).toThrow(new RangeError("broken clock"));
  });

  it("rethrows a TypeError without a code", () => {
    const cli = fake();
    const io: Io = {
      ...cli.io,
      today: () => {
        throw new TypeError("bug");
      },
    };
    expect(() => run(["add", "T"], io)).toThrow(new TypeError("bug"));
  });
});

describe("untrusted text in errors", () => {
  /** Asserts that `cli` printed one error line, with no character that could drive a terminal or break the line, and at most `error: ` and 1,000 characters. */
  function expectOneSafeLine(cli: Fake): void {
    expect(cli.err).toHaveLength(1);
    const [line = ""] = cli.err;
    expect(firstUnsafe(line)).toBeUndefined();
    expect(Array.from(line).length).toBeLessThanOrEqual("error: ".length + 1_000);
  }

  it("escapes a forged line in an argument", () => {
    const cli = seeded();
    expect(run(["show", "1\nerror: forged"], cli.io)).toBe(2);
    expect(cli.err).toEqual(["error: invalid id: 1\\u{a}error: forged (see: pnpm -w roadmap help)"]);
    expect(cli.out).toEqual([]);
  });

  it("escapes a terminal sequence in a command name", () => {
    const cli = fake();
    expect(run(["\u001b[2Jx"], cli.io)).toBe(2);
    expect(cli.err).toEqual(["error: unknown command: \\u{1b}[2Jx (see: pnpm -w roadmap help)"]);
  });

  it("bounds a huge argument, and still says where the usage is", () => {
    const cli = seeded();
    expect(run(["show", "9".repeat(100_000)], cli.io)).toBe(2);
    // The whole line is cut at 1,000 characters, the reason's last one `…`, its hint kept whole.
    expect(cli.err).toEqual([`error: invalid id: ${"9".repeat(952)}… (see: pnpm -w roadmap help)`]);
  });

  it("escapes what a board file holds, field or JSON excerpt, in one line", () => {
    const board: unknown = JSON.parse(serializeBoard(EMPTY));
    const column = fake(JSON.stringify({ ...Object(board), cards: [{ id: 1, title: "T", description: "", column: "\u001b[2J", milestone: "", createdAt: DAY, updatedAt: DAY, tasks: [] }], nextId: 2 }));
    expect(run(["list"], column.io)).toBe(1);
    expect(column.err).toEqual([`error: invalid board.json: unknown column: \\u{1b}[2J (expected: later, next, doing, done)${restoreOf("board.json")}`]);
    const title = fake(JSON.stringify({ ...Object(board), title: "a\u202eb" }));
    expect(run(["validate"], title.io)).toBe(1);
    expect(title.err).toEqual([`error: invalid board.json: title must not hold the control or formatting character \\u{202e}${restoreOf("board.json")}`]);
    // The JSON parser quotes the text it could not read: raw bytes of the file.
    for (const text of ["[1,\u001b[31m\u202e]", `\u001b${"x".repeat(100_000)}`]) {
      expect(thrown(() => JSON.parse(text))).toContain("\u001b");
      const syntax = fake(text);
      expect(run(["validate"], syntax.io)).toBe(1);
      expect(syntax.err[0]).toMatch(/^error: invalid board\.json: not JSON: /u);
      expectOneSafeLine(syntax);
    }
  });

  it.each([
    [["add", "T\u001b"], "title", "\\u{1b}"],
    [["add", "T", "--desc", "d\n"], "description", "\\u{a}"],
    [["add", "T", "--milestone", "M\u2069"], "milestone", "\\u{2069}"],
    [["edit", "1", "--title", "\u200fT"], "title", "\\u{200f}"],
    [["edit", "1", "--desc", "\u2029"], "description", "\\u{2029}"],
    [["edit", "1", "--milestone", "\u061c"], "milestone", "\\u{61c}"],
    [["title", "P\r"], "title", "\\u{d}"],
    [["step", "add", "1", "S\u007f"], "step title", "\\u{7f}"],
    [["step", "edit", "1", "1", "S\u009b"], "step title", "\\u{9b}"],
  ])("refuses a control or formatting character typed in a text, writing nothing: %j", (args, field, escaped) => {
    const cli = seeded();
    expect(run(["step", "add", "1", "S"], cli.io)).toBe(0);
    cli.writes = 0;
    expect(run(args, cli.io)).toBe(1);
    expect(cli.err).toEqual([`error: ${field} must not hold the control or formatting character ${escaped}`]);
    expect(cli.writes).toBe(0);
  });
});

describe("step", () => {
  /** Builds the seeded fake with three steps on card #1 (Install, Build, Ship), output and write count reset. */
  function withSteps(): Fake {
    const cli = seeded();
    expect(run(["step", "add", "1", "Install"], cli.io)).toBe(0);
    expect(run(["step", "add", "#1", "Build"], cli.io)).toBe(0);
    expect(run(["step", "add", "1", "Ship"], cli.io)).toBe(0);
    cli.out.length = 0;
    cli.writes = 0;
    return cli;
  }

  it("adds steps and prints the card with statuses", () => {
    const cli = seeded();
    expect(run(["step", "add", "1", "Install"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["#1  doing  Engine [M1]  steps 0 of 1", "The core", "  1. Install  [In progress]"]);
    expect(boardOf(cli).cards[0]?.steps).toEqual([{ title: "Install", done: false }]);
  });

  it("shows no step in progress for a card outside the doing column", () => {
    const cli = seeded();
    expect(run(["step", "add", "2", "Sketch"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["#2  later  Editor  steps 0 of 1", "  1. Sketch"]);
    expect(run(["step", "done", "2"], cli.io)).toBe(1);
    expect(cli.err).toEqual(["error: #2 has no step in progress"]);
  });

  it("completes the step in progress and moves the tag to the next one", () => {
    const cli = withSteps();
    expect(run(["step", "done", "1"], cli.io)).toBe(0);
    expect(cli.out).toEqual([
      "#1  doing  Engine [M1]  steps 1 of 3",
      "The core",
      "  1. Install  [Done]",
      "  2. Build  [In progress]",
      "  3. Ship",
    ]);
    expect(cli.writes).toBe(1);
  });

  it("completes, reopens, renames and removes a given step", () => {
    const cli = withSteps();
    expect(run(["step", "done", "1", "3"], cli.io)).toBe(0);
    expect(boardOf(cli).cards[0]?.steps.map((step) => step.done)).toEqual([false, false, true]);
    expect(run(["step", "undo", "1", "3"], cli.io)).toBe(0);
    expect(boardOf(cli).cards[0]?.steps.map((step) => step.done)).toEqual([false, false, false]);
    expect(run(["step", "edit", "1", "2", "Compile"], cli.io)).toBe(0);
    expect(run(["step", "rm", "1", "1"], cli.io)).toBe(0);
    expect(boardOf(cli).cards[0]?.steps).toEqual([
      { title: "Compile", done: false },
      { title: "Ship", done: false },
    ]);
    expect(cli.out.at(-1)).toBe("  2. Ship");
  });

  it("shows steps in show and progress in list", () => {
    const cli = withSteps();
    expect(run(["step", "done", "1"], cli.io)).toBe(0);
    cli.out.length = 0;
    expect(run(["list"], cli.io)).toBe(0);
    expect(cli.out).toEqual(["#1  doing  Engine [M1]  steps 1 of 3", "#2  later  Editor"]);
    cli.out.length = 0;
    expect(run(["show", "1"], cli.io)).toBe(0);
    expect(cli.out).toEqual([
      "#1  doing  Engine [M1]  steps 1 of 3",
      "The core",
      "  1. Install  [Done]",
      "  2. Build  [In progress]",
      "  3. Ship",
      `created ${DAY}, updated ${DAY}`,
    ]);
  });

  it.each([
    [["step"], "unknown step action: (none) (expected: add, done, undo, edit, rm, block)"],
    [["step", "close", "1"], "unknown step action: close (expected: add, done, undo, edit, rm, block)"],
    [["step", "toString", "1"], "unknown step action: toString (expected: add, done, undo, edit, rm, block)"],
  ])("rejects an unknown action: %j", (args, message) => {
    const cli = withSteps();
    expect(run(args, cli.io)).toBe(2);
    expect(cli.err).toEqual([`error: ${message} (see: pnpm -w roadmap help)`]);
    expect(cli.writes).toBe(0);
  });

  it.each([
    [["step", "add"], "step add <id> <title>"],
    [["step", "add", "1"], "step add <id> <title>"],
    [["step", "add", "1", "a", "b"], "step add <id> <title>"],
    [["step", "done"], "step done <id> [n]"],
    [["step", "done", "1", "2", "3"], "step done <id> [n]"],
    [["step", "undo", "1"], "step undo <id> <n>"],
    [["step", "undo", "1", "2", "3"], "step undo <id> <n>"],
    [["step", "edit", "1", "2"], "step edit <id> <n> <title>"],
    [["step", "edit", "1", "2", "a", "b"], "step edit <id> <n> <title>"],
    [["step", "rm", "1"], "step rm <id> <n>"],
    [["step", "rm", "1", "2", "3"], "step rm <id> <n>"],
    [["step", "block", "1", "2"], "step block <id> <n> <block|none>"],
    [["step", "block", "1", "2", "3", "4"], "step block <id> <n> <block|none>"],
  ])("rejects wrong arguments: %j", (args, usage) => {
    const cli = withSteps();
    expect(run(args, cli.io)).toBe(2);
    expect(cli.err).toEqual([`error: expected: ${usage} (see: pnpm -w roadmap help)`]);
    expect(cli.writes).toBe(0);
  });

  it("puts steps in blocks, prints each step's block and each block's end, and takes a step out", () => {
    const cli = withSteps();
    expect(run(["step", "block", "1", "1", "1"], cli.io)).toBe(0);
    expect(run(["step", "block", "#1", "3", "1"], cli.io)).toBe(0);
    expect(run(["step", "block", "1", "2", "2"], cli.io)).toBe(0);
    expect(cli.writes).toBe(3);
    expect(boardOf(cli).cards[0]?.steps).toEqual([
      { title: "Install", done: false, block: 1 },
      { title: "Build", done: false, block: 2 },
      { title: "Ship", done: false, block: 1 },
    ]);
    expect(run(["step", "done", "1", "1"], cli.io)).toBe(0);
    expect(run(["step", "done", "1", "3"], cli.io)).toBe(0);
    cli.out.length = 0;
    expect(run(["show", "1"], cli.io)).toBe(0);
    expect(cli.out).toEqual([
      "#1  doing  Engine [M1]  steps 2 of 3",
      "The core",
      "  1. Install  (block 1)  [Done]",
      "  2. Build  (block 2)  [In progress]",
      "  3. Ship  (block 1)  [Done]",
      "  Block 1: steps 1 and 3  [Done]",
      "  Block 2: step 2",
      "  Each block ends with a deep review, its decided fixes, and a pull request whose full check is green.",
      `created ${DAY}, updated ${DAY}`,
    ]);
    expect(run(["step", "undo", "1", "3"], cli.io)).toBe(0);
    expect(run(["step", "done", "1"], cli.io)).toBe(0);
    expect(boardOf(cli).cards[0]?.steps.map((step) => step.done)).toEqual([true, false, true]);
    cli.out.length = 0;
    expect(run(["step", "block", "1", "2", "none"], cli.io)).toBe(0);
    expect(cli.out).toEqual([
      "#1  doing  Engine [M1]  steps 2 of 3",
      "The core",
      "  1. Install  (block 1)  [Done]",
      "  2. Build  [In progress]",
      "  3. Ship  (block 1)  [Done]",
      "  Block 1: steps 1 and 3  [Done]",
      "  Each block ends with a deep review, its decided fixes, and a pull request whose full check is green.",
    ]);
    expect(boardOf(cli).cards[0]?.steps[1]).toEqual({ title: "Build", done: false });
  });

  it("rejects an invalid block and an invalid step of the block command, writing nothing", () => {
    const cli = withSteps();
    expect(run(["step", "block", "1", "1", "0"], cli.io)).toBe(2);
    expect(run(["step", "block", "1", "1", "x"], cli.io)).toBe(2);
    expect(run(["step", "block", "1", "0", "1"], cli.io)).toBe(2);
    expect(run(["step", "block", "1", "9", "1"], cli.io)).toBe(1);
    expect(cli.err).toEqual([
      "error: invalid block: 0 (a number from 1, or none) (see: pnpm -w roadmap help)",
      "error: invalid block: x (a number from 1, or none) (see: pnpm -w roadmap help)",
      "error: invalid step number: 0 (see: pnpm -w roadmap help)",
      "error: invalid step number for #1: 9 (1 to 3)",
    ]);
    expect(cli.writes).toBe(0);
  });

  it("rejects invalid ids and step numbers", () => {
    const cli = withSteps();
    expect(run(["step", "add", "x", "T"], cli.io)).toBe(2);
    expect(run(["step", "done", "1", "x"], cli.io)).toBe(2);
    expect(run(["step", "undo", "x", "1"], cli.io)).toBe(2);
    expect(run(["step", "edit", "1", "0", "T"], cli.io)).toBe(2);
    expect(run(["step", "rm", "1", "9"], cli.io)).toBe(1);
    expect(cli.err).toEqual([
      "error: invalid id: x (see: pnpm -w roadmap help)",
      "error: invalid step number: x (see: pnpm -w roadmap help)",
      "error: invalid id: x (see: pnpm -w roadmap help)",
      "error: invalid step number: 0 (see: pnpm -w roadmap help)",
      "error: invalid step number for #1: 9 (1 to 3)",
    ]);
    expect(cli.writes).toBe(0);
  });
});

describe("guardStreams", () => {
  /** A stream that records its error listeners and what is written to it. */
  function stream(): ErrorSource & { write: (text: string) => void; emit: (error: Error) => void; written: string[] } {
    const listeners: ((error: Error) => void)[] = [];
    const written: string[] = [];
    return {
      on: (_event, listener) => listeners.push(listener),
      write: (text) => {
        written.push(text);
      },
      emit: (error) => {
        listeners.forEach((listener) => {
          listener(error);
        });
      },
      written,
    };
  }

  /** Two guarded fake streams and a count of the failures reported. */
  function guarded(): { stdout: ReturnType<typeof stream>; stderr: ReturnType<typeof stream>; failures: () => number } {
    const stdout = stream();
    const stderr = stream();
    let failures = 0;
    guardStreams(stdout, stderr, () => {
      failures += 1;
    });
    return { stdout, stderr, failures: () => failures };
  }

  /** A stream error as Node reports it, with its system code. */
  const failed = (code: string): Error => Object.assign(new Error(`write ${code}`), { code });

  it("drops a closed stdout silently", () => {
    const { stdout, stderr, failures } = guarded();
    stdout.emit(failed("EPIPE"));
    expect(failures()).toBe(0);
    expect(stderr.written).toStrictEqual([]);
  });

  it("reports any other stdout failure as one error line, then as a failure", () => {
    const { stdout, stderr, failures } = guarded();
    stdout.emit(failed("EIO"));
    expect(stderr.written).toStrictEqual(["error: cannot write to stdout: EIO\n"]);
    expect(failures()).toBe(1);
    stdout.emit(new Error("broken"));
    expect(stderr.written.at(-1)).toBe("error: cannot write to stdout: broken\n");
    expect(failures()).toBe(2);
    // A runtime's text, a newline in it and longer than a line: one line of 1000 characters.
    stdout.emit(new Error(`a\nb${"x".repeat(2000)}`));
    expect(stderr.written.at(-1)).toBe(`error: cannot write to stdout: a\\u{a}b${"x".repeat(961)}…\n`);
  });

  it("ignores every stderr failure", () => {
    const { stdout, stderr, failures } = guarded();
    expect(() => {
      stderr.emit(failed("EPIPE"));
      stderr.emit(failed("EIO"));
    }).not.toThrow();
    expect(failures()).toBe(0);
    expect(stdout.written).toStrictEqual([]);
    expect(stderr.written).toStrictEqual([]);
  });
});

describe("exitAfterStreamFailure", () => {
  it("turns a success into exit code 1 and never replaces a failure's code", () => {
    expect(exitAfterStreamFailure(0)).toBe(1);
    expect(exitAfterStreamFailure(1)).toBe(1);
    expect(exitAfterStreamFailure(2)).toBe(2);
  });
});

describe("failure", () => {
  it("names a system error by its stable code, without repeating the path", () => {
    const missing = Object.assign(new Error("ENOENT: no such file or directory, open '/x'"), { code: "ENOENT" });
    expect(failure(missing)).toBe("ENOENT");
  });

  it("falls back to the message, then to the text of anything thrown", () => {
    expect(failure(new Error("disk missing"))).toBe("disk missing");
    expect(failure(Object.assign(new Error("odd"), { code: 5 }))).toBe("odd");
    expect(failure("plain")).toBe("plain");
  });
});

describe("UsageError", () => {
  it("is a named Error", () => {
    expect(new UsageError("x")).toMatchObject({ name: "UsageError", message: "x" });
  });
});
