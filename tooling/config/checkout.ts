// The root of the checkout a file belongs to, and the files of that checkout: the one walk up
// the folders in the TypeScript of the repository, so that every package's tests find the shared
// files (the test matrix, the conformance corpus) the same way, from wherever they run (Stryker
// runs them from a copy of the package nested deeper in the checkout).
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

/** The file only the root of a checkout holds: the pnpm workspace, which no package copies. */
export const CHECKOUT_MARKER = "pnpm-workspace.yaml";

/**
 * The root of the checkout holding `from` (a file, or a folder ending with `/`): the nearest
 * folder above it, itself included, that holds {@link CHECKOUT_MARKER}, as a URL ending with `/`.
 * The walk ends at the root of the file system, where going up changes nothing (`/`, `/C:/`).
 * @throws {Error} when no folder up to there holds it, naming `from` as a user opens it.
 */
export function checkoutRoot(from: URL): URL {
  for (let folder = new URL("./", from); ; folder = new URL("../", folder)) {
    if (existsSync(new URL(CHECKOUT_MARKER, folder))) {
      return folder;
    }
    if (new URL("../", folder).href === folder.href) {
      throw new Error(`no checkout (${CHECKOUT_MARKER}) holds ${fileURLToPath(from)}`);
    }
  }
}

/**
 * The URL of `relative` (a file, or a folder ending with `/`, from the root of the checkout) in
 * the checkout holding `from` ({@link checkoutRoot}), read there only, never in a folder above it,
 * so that every file a test reads comes from that one checkout (a worktree nested in another
 * checkout and lacking a file never reads the outer one's).
 * @throws {Error} when no checkout holds `from` ({@link checkoutRoot}), or when its root does not
 * hold `relative`, naming the root as a user opens it.
 */
export function inCheckout(relative: string, from: URL): URL {
  const root = checkoutRoot(from);
  const found = new URL(relative, root);
  if (!existsSync(found)) {
    throw new Error(`${relative} not found in the checkout at ${fileURLToPath(root)}`);
  }
  return found;
}
