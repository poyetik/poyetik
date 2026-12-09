// The one reader of a package's manifest in the TypeScript of the repository
// (`MANIFEST_READERS` in eslint.ts, whose rule refuses every other name of the file): it hands
// out named fields (its scripts, the names of its exports), never the version, so that a
// version commit, which changes that field alone, changes nothing a test reads, and reaches
// no package of the light check (xtask's `version_change`).
import { readFileSync } from "node:fs";

/** The file name of a package's manifest: the one place the TypeScript of the repository writes it. */
export const MANIFEST = "package.json";

/**
 * The manifest of the package in `directory` (a URL ending with `/`), parsed: its file and its
 * JSON value, of any shape.
 * @throws {Error} naming the file, when it cannot be read or is no JSON (the error of the read
 * or of the parse its cause).
 */
function manifest(directory: URL): { readonly file: URL; readonly json: unknown } {
  const file = new URL(MANIFEST, directory);
  let text: string;
  try {
    // Decoded as UTF-8, Node's default.
    text = readFileSync(file).toString();
  } catch (error) {
    throw new Error(`${file.pathname}: cannot be read`, { cause: error });
  }
  try {
    return { file, json: JSON.parse(text) };
  } catch (error) {
    throw new Error(`${file.pathname}: no JSON`, { cause: error });
  }
}

/** The object `json` holds under `key`, or undefined when it holds none there (an array is none). */
function objectField(json: unknown, key: string): object | undefined {
  const value: unknown = typeof json === "object" && json !== null ? Reflect.get(json, key) : undefined;
  return typeof value === "object" && value !== null && !Array.isArray(value) ? value : undefined;
}

/**
 * The scripts of the manifest of the package in `directory` (a URL ending with `/`), by name.
 * @throws {Error} naming the file, when it cannot be read or is no JSON (the error of the read
 * or of the parse its cause), or holds no object of scripts whose every value is a string.
 */
export function manifestScripts(directory: URL): Readonly<Record<string, string>> {
  const { file, json } = manifest(directory);
  const scripts = objectField(json, "scripts");
  if (scripts === undefined) {
    throw new Error(`${file.pathname}: no object of scripts`);
  }
  const named: [string, string][] = [];
  for (const [name, script] of Object.entries(scripts)) {
    if (typeof script !== "string") {
      throw new Error(`${file.pathname}: the script ${name} is no string`);
    }
    named.push([name, script]);
  }
  return Object.fromEntries(named);
}

/**
 * The entry points the manifest of the package in `directory` (a URL ending with `/`) exports:
 * the keys of its object of exports (`./web`, `./engine-*.wasm`), in its order.
 * @throws {Error} naming the file, when it cannot be read or is no JSON (the error of the read
 * or of the parse its cause), or holds no object of exports (a package exporting one entry as
 * a string, which no package of the repository does, included).
 */
export function manifestExports(directory: URL): readonly string[] {
  const { file, json } = manifest(directory);
  const exports = objectField(json, "exports");
  if (exports === undefined) {
    throw new Error(`${file.pathname}: no object of exports`);
  }
  return Object.keys(exports);
}
