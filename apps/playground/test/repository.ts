// Files of the checkout outside the package, read by the tests.
import { pathToFileURL } from "node:url";
import { inCheckout } from "@poyetik/config/checkout";

/**
 * The file at `path` (relative to the checkout's root), in the checkout holding the folder the
 * tests run in: under jsdom, module URLs are not file URLs, and the tests also run from a copy
 * of the package (the mutation testing sandbox), deeper in the checkout.
 * @throws {Error} when no checkout holds that folder, or its root lacks `path` ({@link inCheckout}).
 */
export function findUp(path: string): URL {
  return inCheckout(path, pathToFileURL(`${process.cwd()}/`));
}
