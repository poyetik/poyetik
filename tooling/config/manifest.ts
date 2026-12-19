// The one reader of a package's manifest in the TypeScript of the repository
// (`MANIFEST_READERS` in eslint.ts, whose rule refuses every other name of the file): it hands
// out named fields (its scripts, the names of its exports), never the version, so that a
// version commit, which changes that field alone, changes nothing a test reads, and reaches
// no package of the light check (xtask's `version_change`).
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

/** The file name of a package's manifest: the one place the TypeScript of the repository writes it. */
export const MANIFEST = "package.json";

/**
 * The manifest of the package in `directory` (a URL ending with `/`, which a URL without it
 * would resolve the manifest beside, not in), parsed: its file and its JSON value, of any
 * shape. Every error of this module names the file by its path, as a user opens it
 * (`fileURLToPath`), never by its URL's pathname, which encodes spaces and accents.
 * @throws {Error} naming the directory when its URL does not end with `/`; naming the file
 * when it cannot be read, is no UTF-8 or is no JSON (the error of the read, the decoder or the
 * parse its cause).
 */
function manifest(directory: URL): { readonly file: URL; readonly json: unknown } {
  if (!directory.pathname.endsWith("/")) {
    throw new Error(`${fileURLToPath(directory)}: a package's directory is a URL ending with /`);
  }
  const file = new URL(MANIFEST, directory);
  let bytes: Buffer;
  try {
    bytes = readFileSync(file);
  } catch (error) {
    throw new Error(`${fileURLToPath(file)}: cannot be read`, { cause: error });
  }
  let text: string;
  try {
    // UTF-8, refusing what is not, a byte order mark kept for the parse to refuse; built at
    // the read, so that a decoder that cannot be built fails the read that needs it.
    text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch (error) {
    throw new Error(`${fileURLToPath(file)}: no UTF-8`, { cause: error });
  }
  try {
    return { file, json: JSON.parse(text) };
  } catch (error) {
    throw new Error(`${fileURLToPath(file)}: no JSON`, { cause: error });
  }
}

/** The object `json` holds under `key`, or undefined when it holds none there (an array is none). */
function objectField(json: unknown, key: string): object | undefined {
  const value: unknown = typeof json === "object" && json !== null ? Reflect.get(json, key) : undefined;
  return typeof value === "object" && value !== null && !Array.isArray(value) ? value : undefined;
}

/**
 * The scripts of the manifest of the package in `directory` (a URL ending with `/`), by name.
 * @throws {Error} naming the directory when its URL does not end with `/`; naming the file
 * when it cannot be read, is no UTF-8 or is no JSON (the error of the read, the decoder or the
 * parse its cause), or holds no object of scripts whose every value is a string.
 */
export function manifestScripts(directory: URL): Readonly<Record<string, string>> {
  const { file, json } = manifest(directory);
  const scripts = objectField(json, "scripts");
  if (scripts === undefined) {
    throw new Error(`${fileURLToPath(file)}: no object of scripts`);
  }
  const named: [string, string][] = [];
  for (const [name, script] of Object.entries(scripts)) {
    if (typeof script !== "string") {
      throw new Error(`${fileURLToPath(file)}: the script ${name} is no string`);
    }
    named.push([name, script]);
  }
  return Object.fromEntries(named);
}

/**
 * The entry points the manifest of the package in `directory` (a URL ending with `/`) exports,
 * read as Node reads its `exports`: an object whose every key starts with `.` exports its keys
 * (`./web`, `./engine-*.wasm`), in its order, none for `{}`; a string, an array of fallbacks
 * or an object of conditions (`{"types": …, "default": …}`) exports the one entry `.`.
 * @throws {Error} naming the directory when its URL does not end with `/`; naming the file
 * when it cannot be read, is no UTF-8 or is no JSON (the error of the read, the decoder or the
 * parse its cause), holds no exports (none, or null), or exports what Node refuses:
 * a number or a boolean, or an object mixing keys that start with `.` and keys that do not.
 */
export function manifestExports(directory: URL): readonly string[] {
  const { file, json } = manifest(directory);
  const exports: unknown = typeof json === "object" && json !== null ? Reflect.get(json, "exports") : undefined;
  if (exports === undefined || exports === null) {
    throw new Error(`${fileURLToPath(file)}: no exports`);
  }
  if (typeof exports === "string" || Array.isArray(exports)) {
    return ["."];
  }
  if (typeof exports !== "object") {
    throw new Error(`${fileURLToPath(file)}: exports neither a string, an array nor an object`);
  }
  const keys = Object.keys(exports);
  const subpaths = keys.filter((key) => key.startsWith("."));
  if (subpaths.length === keys.length) {
    return keys;
  }
  if (subpaths.length === 0) {
    return ["."];
  }
  throw new Error(`${fileURLToPath(file)}: exports mix subpaths and conditions`);
}
