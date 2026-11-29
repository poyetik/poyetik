// Files of the repository, found by walking up: the tests also run from a copy of the package
// (Stryker's sandbox), deeper in the repository, so no path is fixed.
import { existsSync } from "node:fs";

/**
 * The URL of `relative` (a file, or a directory ending with `/`) in the nearest directory above
 * `from` that holds it, `from` being this folder by default.
 * @throws {Error} When no directory up to the root holds it: the root is where going up changes
 * nothing, `/` here and `/C:/` on Windows, so the walk ends there on every system.
 */
export function upTo(relative: string, from: URL = new URL(import.meta.url)): URL {
  for (let directory = new URL("./", from); ; directory = new URL("../", directory)) {
    const candidate = new URL(relative, directory);
    if (existsSync(candidate)) {
      return candidate;
    }
    if (new URL("../", directory).href === directory.href) {
      throw new Error(`${relative} not found`);
    }
  }
}
