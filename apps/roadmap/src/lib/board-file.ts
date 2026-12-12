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
    load: (id) => (id === RESOLVED ? `export default Uint8Array.from(atob(${JSON.stringify(Buffer.from(read(file)).toString("base64"))}), (character) => character.charCodeAt(0));\n` : undefined),
  };
}
