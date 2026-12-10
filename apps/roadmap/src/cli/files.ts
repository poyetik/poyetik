import { realpathSync, renameSync, rmSync, writeFileSync } from "node:fs";

/** The file operations {@link replaceFile} runs: Node's, or a test's that fail where Node's would. */
export interface FileOperations {
  /** The path `path` names once every symbolic link of it is followed; throws `ENOENT` when it names no file. */
  readonly realpathSync: (path: string) => string;
  /** Writes `text` to the file `path`, creating or truncating it. */
  readonly writeFileSync: (path: string, text: string) => void;
  /** Renames `from` to `to`, replacing `to` at once. */
  readonly renameSync: (from: string, to: string) => void;
  /** Removes the file `path`; nothing when there is none. */
  readonly rmSync: (path: string, options: { readonly force: true }) => void;
}

/** Node's file operations: the system's own resolution of links (`realpath`), whose errors name it. */
const NODE: FileOperations = { realpathSync: (path) => realpathSync.native(path), writeFileSync, renameSync, rmSync };

/**
 * The file `file` names, every symbolic link followed, so that a linked board is written
 * through its link, never replaced by a regular file; `file` itself when it names no file
 * (none yet, or a dangling link, which then becomes a regular file).
 * @throws {Error} the system's error for a path it cannot resolve otherwise (a loop of links).
 */
function target(file: string, operations: FileOperations): string {
  try {
    return operations.realpathSync(file);
  } catch (error: unknown) {
    if (Reflect.get(Object(error), "code") === "ENOENT") {
      return file;
    }
    throw error;
  }
}

/**
 * Replaces the file `file` names with `text` at once: writes the text to a temporary file
 * beside it, named `<file>.<tag>.tmp` (a tag of the writer's own, its process id), then
 * renames it over the file, which the system does whole, so that a write cut short (a full
 * disk, an error) leaves the old file as it was, never half of the new one. A symbolically
 * linked file is written through its link ({@link target}). When the write or the rename
 * fails, the temporary file is removed and the error passes through; if the removal fails
 * too, its error becomes the cause of the first (when that has none and can take one), which
 * stays the one thrown, since it says why the file was not written.
 *
 * Not covered, by design: the new file has the mode a new file gets, not the old one's; a
 * process killed between the write and the rename leaves the temporary file beside the
 * board, which nothing removes; nothing is flushed to the disk before the rename, so a power
 * loss may leave either file cut short.
 * @throws {Error} the resolution's, the write's or the rename's own error.
 */
export function replaceFile(file: string, tag: string, text: string, operations: FileOperations = NODE): void {
  const real = target(file, operations);
  const temporary = `${real}.${tag}.tmp`;
  try {
    operations.writeFileSync(temporary, text);
    operations.renameSync(temporary, real);
  } catch (error: unknown) {
    try {
      operations.rmSync(temporary, { force: true });
    } catch (cleanup: unknown) {
      // The first error stays the one thrown; the cleanup's becomes its cause, as a cause is
      // held (not enumerated), where it has none and can take one (not frozen).
      if (Object.isExtensible(error) && Reflect.get(Object(error), "cause") === undefined) {
        Object.defineProperty(error, "cause", { value: cleanup, writable: true, configurable: true });
      }
    }
    throw error;
  }
}
