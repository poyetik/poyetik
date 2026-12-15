import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { BOARD_MODULE, boardFile, EXTRA_BOARD_MODULE, EXTRA_BOARD_VARIABLE, extraBoardFile, extraBoardPath } from "../src/lib/board-file.ts";

/** A scratch directory per test, removed after it whatever it did. */
let dir = "";

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "roadmap-board-file-"));
});

afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
});

/** The default export of the module whose code is `code`, run as Node runs a module. */
async function exported(code: string): Promise<unknown> {
  const module: unknown = await import(`data:text/javascript;base64,${Buffer.from(code).toString("base64")}`);
  return Reflect.get(Object(module), "default");
}

describe("boardFile", () => {
  it("resolves the board's module alone, to an id no file has", () => {
    const plugin = boardFile(join(dir, "board.json"));
    expect(plugin.name).toBe("roadmap-board");
    expect(BOARD_MODULE).toBe("virtual:roadmap-board");
    expect(plugin.resolveId("virtual:roadmap-board")).toBe("\0virtual:roadmap-board");
    for (const other of ["./board.json", "virtual:roadmap-board?raw", "\0virtual:roadmap-board", ""]) {
      expect(plugin.resolveId(other)).toBeUndefined();
    }
  });

  it("serves the file's bytes exactly, a byte order mark and bytes that are no UTF-8 included", async () => {
    // Every byte value, then the mark and a byte no UTF-8 text holds: a decoder would change them.
    const bytes = new Uint8Array([0xef, 0xbb, 0xbf, ...Array.from({ length: 256 }, (_unused, value) => value), 0xff, 0xc3]);
    const file = join(dir, "board.json");
    writeFileSync(file, bytes);
    const code = boardFile(file).load("\0virtual:roadmap-board") ?? "";
    expect(await exported(code)).toStrictEqual(bytes);
  });

  it("serves an empty file as no bytes", async () => {
    const file = join(dir, "board.json");
    writeFileSync(file, "");
    expect(await exported(boardFile(file).load("\0virtual:roadmap-board") ?? "")).toStrictEqual(new Uint8Array());
  });

  it("reads the file it was given, through the read it was given, when its module loads, and no other module", () => {
    const read: string[] = [];
    const plugin = boardFile("/boards/fixture.json", (path) => {
      read.push(path);
      return new Uint8Array([0x7b, 0x7d]);
    });
    expect(read).toStrictEqual([]);
    for (const other of ["virtual:roadmap-board", "/boards/fixture.json", ""]) {
      expect(plugin.load(other)).toBeUndefined();
    }
    expect(read).toStrictEqual([]);
    expect(plugin.load("\0virtual:roadmap-board")).toBe('export default Uint8Array.from(atob("e30="), (character) => character.charCodeAt(0));\n');
    expect(read).toStrictEqual(["/boards/fixture.json"]);
  });

  it("passes the read's own error through, naming the file", () => {
    const file = join(dir, "missing.json");
    let thrown: unknown;
    try {
      boardFile(file).load("\0virtual:roadmap-board");
    } catch (error) {
      thrown = error;
    }
    expect([Reflect.get(Object(thrown), "code"), Reflect.get(Object(thrown), "path")]).toStrictEqual(["ENOENT", file]);
  });
});

describe("extraBoardPath", () => {
  it("reads the second board's path from its one variable, and nothing from any other", () => {
    expect(EXTRA_BOARD_VARIABLE).toBe("ROADMAP_EXTRA_BOARD");
    expect(extraBoardPath({ ROADMAP_EXTRA_BOARD: "/boards/second.json" })).toBe("/boards/second.json");
    expect(extraBoardPath({ ROADMAP_EXTRA_BOARD: "relative/second.json", ROADMAP_BOARD: "/other.json" })).toBe("relative/second.json");
    // A path of one space is a name a file can have: kept as it is.
    expect(extraBoardPath({ ROADMAP_EXTRA_BOARD: " " })).toBe(" ");
  });

  it("gives no path when the variable is unset, whatever else the environment holds", () => {
    expect(extraBoardPath({})).toBeUndefined();
    expect(extraBoardPath({ ROADMAP_EXTRA_BOARD: undefined, roadmap_extra_board: "/lower.json", ROADMAP_EXTRA_BOARD_: "/longer.json" })).toBeUndefined();
  });

  it("refuses the variable set but empty, which names no file", () => {
    expect(() => extraBoardPath({ ROADMAP_EXTRA_BOARD: "" })).toThrow(new Error("ROADMAP_EXTRA_BOARD is set but empty: give it the path of a board file, or unset it"));
  });
});

describe("extraBoardFile", () => {
  it("resolves the second board's module alone, to an id no file has, apart from the board's", () => {
    const plugin = extraBoardFile(undefined);
    expect(plugin.name).toBe("roadmap-extra-board");
    expect(EXTRA_BOARD_MODULE).toBe("virtual:roadmap-extra-board");
    expect(plugin.resolveId("virtual:roadmap-extra-board")).toBe("\0virtual:roadmap-extra-board");
    for (const other of ["virtual:roadmap-board", "virtual:roadmap-extra-board?raw", "\0virtual:roadmap-extra-board", ""]) {
      expect(plugin.resolveId(other)).toBeUndefined();
    }
    expect(boardFile("/boards/board.json").resolveId("virtual:roadmap-extra-board")).toBeUndefined();
  });

  it("serves null without a second board, reading no file", async () => {
    const read: string[] = [];
    const plugin = extraBoardFile(undefined, (path) => {
      read.push(path);
      return new Uint8Array();
    });
    const code = plugin.load("\0virtual:roadmap-extra-board") ?? "";
    expect(code).toBe("export default null;\n");
    expect(await exported(code)).toBeNull();
    expect(read).toStrictEqual([]);
  });

  it("serves the second board's bytes exactly, read through the read it was given when its module loads, and no other module", async () => {
    const read: string[] = [];
    const plugin = extraBoardFile("/boards/second.json", (path) => {
      read.push(path);
      return new Uint8Array([0xef, 0xbb, 0xbf, 0x7b, 0x7d, 0xff]);
    });
    for (const other of ["virtual:roadmap-extra-board", "\0virtual:roadmap-board", "/boards/second.json", ""]) {
      expect(plugin.load(other)).toBeUndefined();
    }
    expect(read).toStrictEqual([]);
    const code = plugin.load("\0virtual:roadmap-extra-board") ?? "";
    expect(code).toBe('export default Uint8Array.from(atob("77u/e33/"), (character) => character.charCodeAt(0));\n');
    expect(await exported(code)).toStrictEqual(new Uint8Array([0xef, 0xbb, 0xbf, 0x7b, 0x7d, 0xff]));
    expect(read).toStrictEqual(["/boards/second.json"]);
  });

  it("reads the second board from the disk by default, and passes the read's own error through, naming the file", async () => {
    const file = join(dir, "second.json");
    writeFileSync(file, "{}");
    expect(await exported(extraBoardFile(file).load("\0virtual:roadmap-extra-board") ?? "")).toStrictEqual(new Uint8Array([0x7b, 0x7d]));
    const missing = join(dir, "missing.json");
    let thrown: unknown;
    try {
      extraBoardFile(missing).load("\0virtual:roadmap-extra-board");
    } catch (error) {
      thrown = error;
    }
    expect([Reflect.get(Object(thrown), "code"), Reflect.get(Object(thrown), "path")]).toStrictEqual(["ENOENT", missing]);
  });
});
