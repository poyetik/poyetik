import { readFileSync } from "node:fs";

/**
 * The module the page imports the board file's bytes from: a virtual module, which
 * {@link boardFile} writes from the file it is given, so that the page reads the bytes as the
 * CLI reads them (`parseBoardBytes`), never a text decoded otherwise.
 */
export const BOARD_MODULE = "virtual:roadmap-board";

/** The id Vite gives the resolved {@link BOARD_MODULE}: `\0` marks it as no file, which no other plugin reads. */
const RESOLVED = `\0${BOARD_MODULE}`;

/** The hooks of a Vite plugin that {@link boardFile} defines: written here, so that the package depends on no Vite types. */
export interface BoardFilePlugin {
  /** The plugin's name, in Vite's messages. */
  readonly name: string;
  /** The resolved id of {@link BOARD_MODULE}, or `undefined` for any other import. */
  readonly resolveId: (id: string) => string | undefined;
  /** The code of the resolved {@link BOARD_MODULE}, or `undefined` for any other module. */
  readonly load: (id: string) => string | undefined;
}

/**
 * The Vite plugin that serves {@link BOARD_MODULE}: a module whose default export is the bytes
 * of `file`, read when the module is loaded (each build), through `read` (Node's by default),
 * and written as base64 into the module's code, which decodes them back exactly.
 * @throws {Error} from `load`, the read's own error, naming the file in Node's words.
 */
export function boardFile(file: string, read: (path: string) => Uint8Array = readFileSync): BoardFilePlugin {
  return {
    name: "roadmap-board",
    resolveId: (id) => (id === BOARD_MODULE ? RESOLVED : undefined),
    load: (id) => (id === RESOLVED ? bytesModule(read(file)) : undefined),
  };
}

/** The code of a module whose default export is `bytes`, written as base64, which decodes back exactly. */
function bytesModule(bytes: Uint8Array): string {
  return `export default Uint8Array.from(atob(${JSON.stringify(Buffer.from(bytes).toString("base64"))}), (character) => character.charCodeAt(0));\n`;
}

/**
 * The module the page imports a second board's bytes from, or `null` when no second board is
 * given: written by {@link extraBoardFile}, read by the page as it reads {@link BOARD_MODULE}.
 */
export const EXTRA_BOARD_MODULE = "virtual:roadmap-extra-board";

/** The id Vite gives the resolved {@link EXTRA_BOARD_MODULE}, no file's, as {@link RESOLVED} is. */
const RESOLVED_EXTRA = `\0${EXTRA_BOARD_MODULE}`;

/**
 * The environment variable that names a second board file, whose cards the page shows beside
 * the board's, each with its origin: read by the Astro configuration at each build, never set
 * by the published build.
 */
export const EXTRA_BOARD_VARIABLE = "ROADMAP_EXTRA_BOARD";

/**
 * The path of the second board file the environment names ({@link EXTRA_BOARD_VARIABLE}), or
 * `undefined` when the variable is not set.
 * @throws {Error} when the variable is set but empty, which names no file: an empty value is
 * refused rather than read as unset, so that a path lost on its way (an unset shell variable
 * expanded in it) never builds the page without the board it was meant to show.
 */
export function extraBoardPath(env: Readonly<Record<string, string | undefined>>): string | undefined {
  const path = env[EXTRA_BOARD_VARIABLE];
  if (path === "") {
    throw new Error(`${EXTRA_BOARD_VARIABLE} is set but empty: give it the path of a board file, or unset it`);
  }
  return path;
}

/**
 * The Vite plugin that serves {@link EXTRA_BOARD_MODULE}: a module whose default export is the
 * bytes of `file`, read when the module is loaded, as {@link boardFile} serves them, or `null`
 * when `file` is `undefined`, so that a build without a second board reads no file.
 * @throws {Error} from `load`, the read's own error, naming the file in Node's words.
 */
export function extraBoardFile(file: string | undefined, read: (path: string) => Uint8Array = readFileSync): BoardFilePlugin {
  return {
    name: "roadmap-extra-board",
    resolveId: (id) => (id === EXTRA_BOARD_MODULE ? RESOLVED_EXTRA : undefined),
    load: (id) => {
      if (id !== RESOLVED_EXTRA) {
        return undefined;
      }
      return file === undefined ? "export default null;\n" : bytesModule(read(file));
    },
  };
}
