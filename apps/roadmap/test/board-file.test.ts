import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { BOARD_MODULE, boardFile } from "../src/lib/board-file.ts";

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
