// Files of the repository, found from its root: the tests also run from a copy of the package
// (Stryker's sandbox), deeper in the repository, so no path is fixed.
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

/** The file only the root of a checkout holds: the pnpm workspace, which no package copies. */
const ROOT_MARKER = "pnpm-workspace.yaml";

/**
 * The URL of `relative` (a file, or a directory ending with `/`, from the root of the checkout) in
 * the checkout holding `from`, this folder by default: its root is the nearest directory above
 * `from` that holds the pnpm workspace, found once, and `relative` is read there only, never in
 * a directory above it, so that every file the tests read comes from that one checkout (a
 * worktree inside another checkout lacking a file never reads the outer one's).
 * @throws {Error} When no directory up to the root of the file system holds the workspace (the
 * root is where going up changes nothing, `/` here and `/C:/` on Windows, so the walk ends there
 * on every system), or when the checkout's root does not hold `relative`; either names the
 * directory by its path, as a user opens it (`fileURLToPath`).
 */
export function upTo(relative: string, from: URL = new URL(import.meta.url)): URL {
  for (let directory = new URL("./", from); ; directory = new URL("../", directory)) {
    if (existsSync(new URL(ROOT_MARKER, directory))) {
      const candidate = new URL(relative, directory);
      if (!existsSync(candidate)) {
        throw new Error(`${relative} not found in the checkout at ${fileURLToPath(directory)}`);
      }
      return candidate;
    }
    if (new URL("../", directory).href === directory.href) {
      throw new Error(`${relative} not found: no checkout (${ROOT_MARKER}) holds ${fileURLToPath(from)}`);
    }
  }
}
