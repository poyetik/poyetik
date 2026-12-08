import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { replaceFile, type FileOperations } from "../src/cli/files.ts";

/** A scratch directory per test, removed after it whatever it did. */
let dir = "";

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "roadmap-files-"));
});

afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
});

describe("replaceFile", () => {
  it("replaces the file with the text, leaving no temporary file", () => {
    const file = join(dir, "board.json");
    writeFileSync(file, "old\n");
    replaceFile(file, `${file}.7.tmp`, "new\n");
    expect(readFileSync(file, "utf8")).toBe("new\n");
    expect(readdirSync(dir)).toStrictEqual(["board.json"]);
  });

  it("creates the file when there is none", () => {
    const file = join(dir, "board.json");
    replaceFile(file, `${file}.7.tmp`, "new\n");
    expect(readFileSync(file, "utf8")).toBe("new\n");
    expect(readdirSync(dir)).toStrictEqual(["board.json"]);
  });

  it("removes the temporary file and passes the error through when the rename fails", () => {
    const failure = new Error("EXDEV: cross-device link not permitted");
    const written: string[] = [];
    const removed: string[] = [];
    const operations: FileOperations = {
      writeFileSync: (path) => {
        written.push(path);
      },
      renameSync: () => {
        throw failure;
      },
      rmSync: (path) => {
        removed.push(path);
      },
    };
    expect(() => {
      replaceFile("board.json", "board.json.7.tmp", "new\n", operations);
    }).toThrow(failure);
    expect(written).toStrictEqual(["board.json.7.tmp"]);
    expect(removed).toStrictEqual(["board.json.7.tmp"]);
  });

  it("keeps the old file whole when the rename fails on a real directory in its place", () => {
    // A directory holding a file where the board should be: the system refuses the rename.
    const file = join(dir, "board.json");
    mkdirSync(file);
    writeFileSync(join(file, "inside"), "kept\n");
    // The rename's own error, whose code the system chooses (EISDIR on Linux, ENOTEMPTY on macOS).
    let thrown: unknown;
    try {
      replaceFile(file, `${file}.7.tmp`, "new\n");
    } catch (error) {
      thrown = error;
    }
    expect(Reflect.get(Object(thrown), "syscall")).toBe("rename");
    expect(readFileSync(join(file, "inside"), "utf8")).toBe("kept\n");
    expect(existsSync(`${file}.7.tmp`)).toBe(false);
  });

  it("passes the write's own error through when it creates no temporary file, which nothing then removes", () => {
    // A missing directory: the write fails before any file exists, and removing the
    // temporary file finds none, which only a forced removal accepts.
    const file = join(dir, "missing", "board.json");
    let thrown: unknown;
    try {
      replaceFile(file, `${file}.7.tmp`, "new\n");
    } catch (error) {
      thrown = error;
    }
    expect([Reflect.get(Object(thrown), "code"), Reflect.get(Object(thrown), "syscall")]).toStrictEqual(["ENOENT", "open"]);
    expect(readdirSync(dir)).toStrictEqual([]);
  });

  it("removes the temporary file and passes the error through when the write fails", () => {
    const failure = new Error("ENOSPC: no space left on device");
    const removed: string[] = [];
    const operations: FileOperations = {
      writeFileSync: () => {
        throw failure;
      },
      renameSync: () => {
        throw new Error("never renamed after a failed write");
      },
      rmSync: (path) => {
        removed.push(path);
      },
    };
    expect(() => {
      replaceFile("board.json", "board.json.7.tmp", "new\n", operations);
    }).toThrow(failure);
    expect(removed).toStrictEqual(["board.json.7.tmp"]);
  });
});
