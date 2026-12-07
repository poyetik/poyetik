import { renameSync, rmSync, writeFileSync } from "node:fs";

/** The file operations {@link replaceFile} runs: Node's, or a test's that fail where Node's would. */
export interface FileOperations {
  /** Writes `text` to the file `path`, creating or truncating it. */
  readonly writeFileSync: (path: string, text: string) => void;
  /** Renames `from` to `to`, replacing `to` at once. */
  readonly renameSync: (from: string, to: string) => void;
  /** Removes the file `path`; nothing when there is none. */
  readonly rmSync: (path: string, options: { readonly force: true }) => void;
}

/** Node's file operations. */
const NODE: FileOperations = { writeFileSync, renameSync, rmSync };

/**
 * Replaces the file `file` with `text` at once: writes the text to `temporary` beside it, then
 * renames it over `file`, which the system does whole, so that a write cut short (a full
 * disk, a process killed) leaves the old file as it was, never half of the new one. When the
 * write or the rename fails, the temporary file is removed and the error passes through.
 * @throws {Error} the write's or the rename's own error.
 */
export function replaceFile(file: string, temporary: string, text: string, operations: FileOperations = NODE): void {
  try {
    operations.writeFileSync(temporary, text);
    operations.renameSync(temporary, file);
  } catch (error) {
    operations.rmSync(temporary, { force: true });
    throw error;
  }
}
