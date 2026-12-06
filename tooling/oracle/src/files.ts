/**
 * The oracle's access to the disk: files read with a size limit, never more than one byte
 * past it, and directories listed; every failure is an `Error` naming the path and its
 * cause in stable words (a system error code, never Node's sentence, which repeats the path).
 */

import { closeSync, constants, fstatSync, openSync, readdirSync, readSync } from "node:fs";
import type { Pieces } from "./visual-oracle.ts";

/** The size of each read: a case file is read in one, a WAV file in as many as it needs. */
const CHUNK_BYTES = 64 * 1024;

/** Why a file operation failed: a system error by its code (`ENOENT`, `EISDIR`), anything else by its message. */
function cause(error: unknown): string {
  const code: unknown = Reflect.get(Object(error), "code");
  return typeof code === "string" ? code : String(Reflect.get(Object(error), "message"));
}

/** Runs `action`, turning its failure into an `Error` saying what could not be done to `path` and why. */
function naming<T>(what: string, path: string, action: () => T): T {
  try {
    return action();
  } catch (error) {
    throw new Error(`cannot ${what} ${path}: ${cause(error)}`, { cause: error });
  }
}

/**
 * The bytes of the regular file at `path`, of at most `limit` bytes. Reads at most
 * `limit` + 1 bytes, whatever the file holds or claims: a file that grows while it is
 * read, or a huge one, is refused, never loaded whole; and anything but a regular file (a
 * directory, a FIFO that would block, a device that never ends) is refused before a read.
 * @throws {Error} Naming `path`, when it cannot be opened or read, is not a regular file,
 * or holds more than `limit` bytes.
 */
export function readBounded(path: string, limit: number): Uint8Array {
  return naming("read", path, () => {
    // Without waiting: opening a FIFO for reading would otherwise block until a writer comes.
    const descriptor = openSync(path, constants.O_RDONLY | constants.O_NONBLOCK);
    try {
      if (!fstatSync(descriptor).isFile()) {
        throw new Error("not a regular file");
      }
      const chunks: Uint8Array[] = [];
      let total = 0;
      for (;;) {
        const chunk = new Uint8Array(Math.min(CHUNK_BYTES, limit + 1 - total));
        const read = readSync(descriptor, chunk);
        if (read === 0) {
          break;
        }
        chunks.push(chunk.subarray(0, read));
        total += read;
        if (total > limit) {
          throw new Error(`larger than ${String(limit)} bytes`);
        }
      }
      const bytes = new Uint8Array(total);
      let at = 0;
      for (const chunk of chunks) {
        bytes.set(chunk, at);
        at += chunk.length;
      }
      return bytes;
    } finally {
      closeSync(descriptor);
    }
  });
}

/**
 * Runs `use` on the regular file at `path`, opened for reading from its start: its size when
 * opened, and a reader that fills a buffer with its next bytes (fewer only at its end): the
 * {@link Pieces} the visual judge reads. The
 * file is closed after `use`, whatever it does; anything but a regular file is refused
 * before a read, as {@link readBounded} refuses it.
 * @throws {Error} Naming `path`, when it cannot be opened or read, or is not a regular file.
 */
export function withFile<T>(path: string, use: (file: Pieces) => T): T {
  // Without waiting: opening a FIFO for reading would otherwise block until a writer comes.
  const descriptor = naming("read", path, () => openSync(path, constants.O_RDONLY | constants.O_NONBLOCK));
  // From the open on, the one place the file is closed, whatever fails after it.
  try {
    const size = naming("read", path, () => {
      const stats = fstatSync(descriptor);
      if (!stats.isFile()) {
        throw new Error("not a regular file");
      }
      return stats.size;
    });
    const read = (into: Uint8Array): number =>
      naming("read", path, () => {
        let filled = 0;
        for (;;) {
          const got = readSync(descriptor, into.subarray(filled));
          filled += got;
          if (got === 0 || filled === into.length) {
            return filled;
          }
        }
      });
    return use({ size, read });
  } finally {
    closeSync(descriptor);
  }
}

/**
 * The names of the entries of the directory `dir`, in any order.
 * @throws {Error} Naming `dir`, when it cannot be listed.
 */
export function listNames(dir: string): string[] {
  return naming("list", dir, () => readdirSync(dir));
}
