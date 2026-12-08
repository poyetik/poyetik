/** The one reader of a package's manifest (MANIFEST_READERS): it may name the file. */
export const MANIFEST = "package.json";

/** Its URL in `directory`, named again: still allowed here. */
export function manifestUrl(directory: URL): URL {
  return new URL("package.json", directory);
}
