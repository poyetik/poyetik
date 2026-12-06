import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type * as Fs from "node:fs";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { listNames, readBounded, withFile } from "../src/files.ts";

/** The size of every read `readBounded` asked for, recorded by the mocked `readSync` (hoisted with it). */
const asked: number[] = vi.hoisted(() => []);
/** Whether the mocked `readSync` fails, as a disk error would, with `EIO`. */
const failing = vi.hoisted(() => ({ reads: false, stats: false, shortest: 0 }));
/** The descriptors opened and not closed yet, recorded by the mocked `openSync` and `closeSync`. */
const open: Set<number> = vi.hoisted(() => new Set<number>());

vi.mock("node:fs", async (original) => {
  const fs = await original<typeof Fs>();
  return {
    ...fs,
    openSync: (path: string, flags: number): number => {
      // A FIFO opened without O_NONBLOCK would block until a writer comes, and no test timeout
      // can interrupt a synchronous open: fail at once instead, so that a reader that drops
      // the flag fails its test rather than hanging it.
      if ((flags & fs.constants.O_NONBLOCK) === 0 && fs.statSync(path, { throwIfNoEntry: false })?.isFIFO() === true) {
        throw Object.assign(new Error("EWOULDBLOCK: would block, open"), { code: "EWOULDBLOCK" });
      }
      const descriptor = fs.openSync(path, flags);
      open.add(descriptor);
      return descriptor;
    },
    closeSync: (descriptor: number): void => {
      open.delete(descriptor);
      fs.closeSync(descriptor);
    },
    fstatSync: (descriptor: number): Fs.Stats => {
      if (failing.stats) {
        throw Object.assign(new Error("EIO: i/o error, fstat"), { code: "EIO" });
      }
      return fs.fstatSync(descriptor);
    },
    readSync: (descriptor: number, buffer: Uint8Array): number => {
      asked.push(buffer.length);
      if (failing.reads) {
        throw Object.assign(new Error("EIO: i/o error, read"), { code: "EIO" });
      }
      // A read of at most `shortest` bytes when set, as a pipe or a slow disk may give.
      return fs.readSync(descriptor, failing.shortest > 0 ? buffer.subarray(0, failing.shortest) : buffer);
    },
  };
});

/** The temporary directory of the current test. */
let dir = "";

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "oracle-files-"));
  asked.length = 0;
  failing.reads = false;
  failing.stats = false;
  failing.shortest = 0;
});

afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
  // Every file opened is closed, whether it was read or refused.
  expect(open.size).toBe(0);
});

/** A file of `size` bytes, each its index modulo 251, in the test's directory. */
function file(size: number): string {
  const path = join(dir, `${String(size)}.bin`);
  writeFileSync(path, Uint8Array.from({ length: size }, (_empty, index) => index % 251));
  return path;
}

test("reads a file up to its limit, whole and unchanged", () => {
  for (const size of [0, 1, 65_536, 200_000]) {
    const bytes = readBounded(file(size), 200_000);
    expect(bytes).toStrictEqual(new Uint8Array(Uint8Array.from({ length: size }, (_empty, index) => index % 251)));
  }
});

test("refuses a file one byte past its limit, reading no more than that byte", () => {
  const path = file(300_000);
  expect(() => readBounded(path, 100_000)).toThrow(new Error(`cannot read ${path}: larger than 100000 bytes`));
  expect(asked.reduce((sum, size) => sum + size, 0)).toBe(100_001);
  expect(Math.max(...asked)).toBe(65_536);
  const exact = file(100_001);
  expect(() => readBounded(exact, 100_000)).toThrow(new Error(`cannot read ${exact}: larger than 100000 bytes`));
  const one = file(1);
  expect(() => readBounded(one, 0)).toThrow(new Error(`cannot read ${one}: larger than 0 bytes`));
});

test("refuses anything but a regular file before reading it", () => {
  const sub = join(dir, "sub");
  mkdirSync(sub);
  expect(() => readBounded(sub, 10)).toThrow(new Error(`cannot read ${sub}: not a regular file`));
  expect(asked).toStrictEqual([]);
});

test("names a missing file by its error code, not by Node's sentence", () => {
  const missing = join(dir, "missing.json");
  expect(() => readBounded(missing, 10)).toThrow(new Error(`cannot read ${missing}: ENOENT`));
  // The system error stays the cause.
  let thrown: unknown;
  try {
    readBounded(missing, 10);
  } catch (error) {
    thrown = error;
  }
  expect(Reflect.get(Object(Reflect.get(Object(thrown), "cause")), "code")).toBe("ENOENT");
  // A path through a file: its parent is not a directory, whatever the permissions.
  const through = join(file(1), "x");
  expect(() => readBounded(through, 10)).toThrow(new Error(`cannot read ${through}: ENOTDIR`));
});

test("lists a directory, or names it by its error code", () => {
  file(3);
  file(4);
  expect(listNames(dir).sort()).toStrictEqual(["3.bin", "4.bin"]);
  const missing = join(dir, "none");
  expect(() => listNames(missing)).toThrow(new Error(`cannot list ${missing}: ENOENT`));
});

test("reads a file in order, each read filling the buffer but the last, and closes it after use", () => {
  const path = file(10);
  const seen = withFile(path, (opened) => {
    const first = new Uint8Array(4);
    const second = new Uint8Array(4);
    const third = new Uint8Array(4);
    return { size: opened.size, counts: [opened.read(first), opened.read(second), opened.read(third), opened.read(new Uint8Array(1))], bytes: [...first, ...second, ...third.subarray(0, 2)] };
  });
  expect(seen).toStrictEqual({ size: 10, counts: [4, 4, 2, 0], bytes: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9] });
});

test("fills a buffer larger than one read of the system, from as many reads as it takes", () => {
  const path = file(200_000);
  const bytes = withFile(path, (opened) => {
    const into = new Uint8Array(200_000);
    expect(opened.read(into)).toBe(200_000);
    return into;
  });
  expect(bytes).toStrictEqual(Uint8Array.from({ length: 200_000 }, (_empty, index) => index % 251));
});

test("closes the file when its use throws, and lets the error through", () => {
  const path = file(3);
  expect(() =>
    withFile(path, () => {
      throw new Error("used and failed");
    }),
  ).toThrow(new Error("used and failed"));
});

test("refuses to open anything but a regular file, and names a missing one by its error code", () => {
  mkdirSync(join(dir, "folder"));
  expect(() => withFile(join(dir, "folder"), () => 0)).toThrow(new Error(`cannot read ${join(dir, "folder")}: not a regular file`));
  expect(() => withFile(join(dir, "none"), () => 0)).toThrow(new Error(`cannot read ${join(dir, "none")}: ENOENT`));
});

test("names a file whose read fails by its error code, and still closes it", () => {
  const path = file(8);
  expect(() =>
    withFile(path, (opened) => {
      failing.reads = true;
      return opened.read(new Uint8Array(8));
    }),
  ).toThrow(new Error(`cannot read ${path}: EIO`));
});

test("fills each buffer from as many short reads as it takes, never asking a read of nothing", () => {
  const path = file(10);
  failing.shortest = 3;
  const seen = withFile(path, (opened) => {
    const first = new Uint8Array(7);
    const second = new Uint8Array(7);
    return { counts: [opened.read(first), opened.read(second)], bytes: [...first, ...second.subarray(0, 3)] };
  });
  expect(seen).toStrictEqual({ counts: [7, 3], bytes: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9] });
  // 3 + 3 + 1 bytes fill the first buffer, then 3 bytes and the end of the file the second:
  // every read asks for what is left of the buffer.
  expect(asked).toStrictEqual([7, 4, 1, 7, 4]);
});

test("closes the file when its status cannot be read, for either reader", () => {
  const path = file(4);
  failing.stats = true;
  expect(() => withFile(path, () => 0)).toThrow(new Error(`cannot read ${path}: EIO`));
  expect(() => readBounded(path, 4)).toThrow(new Error(`cannot read ${path}: EIO`));
});

test("refuses a FIFO before reading it, without waiting for a writer, in either reader", () => {
  const pipe = join(dir, "pipe");
  const made = spawnSync("mkfifo", [pipe], { encoding: "utf8" });
  expect([made.status, made.stderr]).toStrictEqual([0, ""]);
  expect(() => withFile(pipe, () => 0)).toThrow(new Error(`cannot read ${pipe}: not a regular file`));
  expect(() => readBounded(pipe, 10)).toThrow(new Error(`cannot read ${pipe}: not a regular file`));
  expect(asked).toStrictEqual([]);
});
