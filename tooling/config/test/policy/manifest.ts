/** A root `manifest.ts` of a package other than `@poyetik/config`: refused like any file, twice. */
export const MANIFEST = "package.json";

/** Its URL in `directory`, named again: refused too, since only the config's own reader is exempt. */
export function manifestUrl(directory: URL): URL {
  return new URL("package.json", directory);
}
