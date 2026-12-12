import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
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

/** The `code` and `syscall` of a system error, as Node reports them. */
function codeAndCall(error: unknown): readonly unknown[] {
  return [Reflect.get(Object(error), "code"), Reflect.get(Object(error), "syscall")];
}

/** What `action` throws, or a marker when it throws nothing. */
function thrownBy(action: () => void): unknown {
  try {
    action();
  } catch (error) {
    return error;
  }
  return "nothing thrown";
}

/** Fake operations over a board that is no link: each call recorded, each step failing as given. */
function operations(failures: { readonly write?: Error; readonly rename?: Error; readonly remove?: Error }, calls: string[]): FileOperations {
  const fail = (failure: Error | undefined): void => {
    if (failure !== undefined) {
      throw failure;
    }
  };
  return {
    realpathSync: (path) => {
      calls.push(`realpath ${path}`);
      return `/real/${path}`;
    },
    writeFileSync: (path) => {
      calls.push(`write ${path}`);
      fail(failures.write);
    },
    renameSync: (from, to) => {
      calls.push(`rename ${from} ${to}`);
      fail(failures.rename);
    },
    rmSync: (path) => {
      calls.push(`remove ${path}`);
      fail(failures.remove);
    },
  };
}

describe("replaceFile", () => {
  it("replaces the file with the text, leaving no temporary file", () => {
    const file = join(dir, "board.json");
    writeFileSync(file, "old\n");
    replaceFile(file, "7", "new\n");
    expect(readFileSync(file, "utf8")).toBe("new\n");
    expect(readdirSync(dir)).toStrictEqual(["board.json"]);
  });

  it("creates the file when there is none", () => {
    const file = join(dir, "board.json");
    replaceFile(file, "7", "new\n");
    expect(readFileSync(file, "utf8")).toBe("new\n");
    expect(readdirSync(dir)).toStrictEqual(["board.json"]);
  });

  it("writes through a symbolically linked board into the file it links to, beside which it writes its temporary file", () => {
    const real = join(dir, "real");
    mkdirSync(real);
    writeFileSync(join(real, "board.json"), "old\n");
    const link = join(dir, "board.json");
    symlinkSync(join(real, "board.json"), link);
    replaceFile(link, "7", "new\n");
    expect(lstatSync(link).isSymbolicLink()).toBe(true);
    expect(readFileSync(join(real, "board.json"), "utf8")).toBe("new\n");
    expect([readdirSync(dir), readdirSync(real)]).toStrictEqual([["board.json", "real"], ["board.json"]]);
  });

  it("creates a regular file in place of a dangling link, which names no file to write through", () => {
    const link = join(dir, "board.json");
    symlinkSync(join(dir, "gone.json"), link);
    replaceFile(link, "7", "new\n");
    expect(lstatSync(link).isFile()).toBe(true);
    expect(readFileSync(link, "utf8")).toBe("new\n");
    expect(readdirSync(dir)).toStrictEqual(["board.json"]);
  });

  it("passes through a failure to resolve the board's links, writing nothing", () => {
    // A link to itself: the system refuses to resolve it (ELOOP), which no write would mend.
    const link = join(dir, "board.json");
    symlinkSync(link, link);
    expect(codeAndCall(thrownBy(() => {
      replaceFile(link, "7", "new\n");
    }))).toStrictEqual(["ELOOP", "realpath"]);
    expect(readdirSync(dir)).toStrictEqual(["board.json"]);
  });

  it("removes the temporary file and passes the error through when the rename fails", () => {
    const failure = new Error("EXDEV: cross-device link not permitted");
    const calls: string[] = [];
    expect(thrownBy(() => {
      replaceFile("board.json", "7", "new\n", operations({ rename: failure }, calls));
    })).toBe(failure);
    expect(failure.cause).toBeUndefined();
    expect(calls).toStrictEqual([
      "realpath board.json",
      "write /real/board.json.7.tmp",
      "rename /real/board.json.7.tmp /real/board.json",
      "remove /real/board.json.7.tmp",
    ]);
  });

  it("keeps the old file whole when the rename fails on a real directory in its place", () => {
    // A directory holding a file where the board should be: the system refuses the rename,
    // EISDIR on macOS (run on darwin, onto a full and an empty directory alike) and on Linux,
    // whose rename(2) gives it for a file renamed onto a directory.
    const file = join(dir, "board.json");
    mkdirSync(file);
    writeFileSync(join(file, "inside"), "kept\n");
    expect(codeAndCall(thrownBy(() => {
      replaceFile(file, "7", "new\n");
    }))).toStrictEqual(["EISDIR", "rename"]);
    expect(readFileSync(join(file, "inside"), "utf8")).toBe("kept\n");
    expect(existsSync(`${file}.7.tmp`)).toBe(false);
  });

  it("passes the write's own error through when it creates no temporary file, which nothing then removes", () => {
    // A missing directory: the write fails before any file exists, and removing the
    // temporary file finds none, which only a forced removal accepts.
    const file = join(dir, "missing", "board.json");
    const thrown = thrownBy(() => {
      replaceFile(file, "7", "new\n");
    });
    expect(codeAndCall(thrown)).toStrictEqual(["ENOENT", "open"]);
    expect(Reflect.get(Object(thrown), "cause")).toBeUndefined();
    expect(readdirSync(dir)).toStrictEqual([]);
  });

  it("removes the temporary file and passes the error through when the write fails", () => {
    const failure = new Error("ENOSPC: no space left on device");
    const calls: string[] = [];
    expect(thrownBy(() => {
      replaceFile("board.json", "7", "new\n", operations({ write: failure }, calls));
    })).toBe(failure);
    expect(failure.cause).toBeUndefined();
    expect(calls).toStrictEqual(["realpath board.json", "write /real/board.json.7.tmp", "remove /real/board.json.7.tmp"]);
  });

  it("keeps the write's error when the cleanup fails too, the cleanup's error its cause", () => {
    const [failure, cleanup] = [new Error("ENOSPC: no space left on device"), new Error("EACCES: permission denied")];
    const calls: string[] = [];
    expect(thrownBy(() => {
      replaceFile("board.json", "7", "new\n", operations({ write: failure, remove: cleanup }, calls));
    })).toBe(failure);
    expect(failure.cause).toBe(cleanup);
    // Held as Node holds a cause it is given: writable and configurable, never enumerated.
    expect(Object.getOwnPropertyDescriptor(failure, "cause")).toStrictEqual({ value: cleanup, writable: true, enumerable: false, configurable: true });
    expect(calls).toStrictEqual(["realpath board.json", "write /real/board.json.7.tmp", "remove /real/board.json.7.tmp"]);
  });

  it("keeps the rename's error when the cleanup fails too, the cleanup's error its cause", () => {
    const [failure, cleanup] = [new Error("EXDEV: cross-device link not permitted"), new Error("EACCES: permission denied")];
    expect(thrownBy(() => {
      replaceFile("board.json", "7", "new\n", operations({ rename: failure, remove: cleanup }, []));
    })).toBe(failure);
    expect(failure.cause).toBe(cleanup);
    // Held as Node holds a cause it is given: writable and configurable, never enumerated.
    expect(Object.getOwnPropertyDescriptor(failure, "cause")).toStrictEqual({ value: cleanup, writable: true, enumerable: false, configurable: true });
  });

  it("keeps a cause the failure already has, and a frozen failure as it is, when the cleanup fails too", () => {
    const [earlier, cleanup] = [new Error("the disk's own report"), new Error("EACCES: permission denied")];
    const failure = new Error("EIO: i/o error", { cause: earlier });
    expect(thrownBy(() => { replaceFile("board.json", "7", "new\n", operations({ write: failure, remove: cleanup }, [])); })).toBe(failure);
    expect(failure.cause).toBe(earlier);
    // A failure that can take no cause is still the one thrown, never the cleanup's.
    const frozen = Object.freeze(new Error("EIO: i/o error"));
    expect(thrownBy(() => { replaceFile("board.json", "7", "new\n", operations({ write: frozen, remove: cleanup }, [])); })).toBe(frozen);
    expect(frozen.cause).toBeUndefined();
  });

  it("keeps the write's error when a directory stands at the temporary path, which the cleanup cannot remove", () => {
    // A directory left at the temporary path (a reused process id): the write fails on it, and
    // the removal, which removes no directory, fails too; the write's error says why.
    const file = join(dir, "board.json");
    writeFileSync(file, "old\n");
    mkdirSync(`${file}.7.tmp`);
    const thrown = thrownBy(() => {
      replaceFile(file, "7", "new\n");
    });
    expect(codeAndCall(thrown)).toStrictEqual(["EISDIR", "open"]);
    expect(codeAndCall(Reflect.get(Object(thrown), "cause"))).toStrictEqual(["ERR_FS_EISDIR", "rm"]);
    expect(readFileSync(file, "utf8")).toBe("old\n");
    expect(readdirSync(dir)).toStrictEqual(["board.json", "board.json.7.tmp"]);
  });
});
