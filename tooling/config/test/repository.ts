import path from "node:path";
import { fileURLToPath } from "node:url";
import { checkoutRoot } from "../checkout.ts";

/** The root of the repository, as a path: the checkout holding this file ({@link checkoutRoot}). */
export function repository(): string {
  // Without its trailing slash, as the tests join their paths to it.
  return path.resolve(fileURLToPath(checkoutRoot(new URL(import.meta.url))));
}
