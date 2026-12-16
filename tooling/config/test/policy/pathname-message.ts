// Finding M36 of the first deep review of #24 step 42: a file named in an error by its URL's
// `pathname`, which a URL encodes (a space as `%20`, an accent as its bytes), never the path a
// user opens. Refused in a template, a sum and alone, in any error constructed by its name or
// a namespace's, with `new` or called without it (an error class called is constructed); none for the path a user opens, nor for a `pathname` outside an error.
import { fileURLToPath } from "node:url";

/** A namespace holding an error class. */
declare const errors: { readonly CommandError: new (message: string) => Error };

/** The file a message names. */
const file = new URL("file:///tmp/a%20b/data.json");

/** Each error naming the file by its URL's `pathname`. */
export const refused = [
  new Error(`${file.pathname}: no object of scripts`),
  new RangeError("cannot read " + file.pathname),
  new TypeError(file.pathname),
  new errors.CommandError(`missing: ${file.pathname}`),
  Error(`${file.pathname}: no object of scripts`),
  TypeError(file.pathname),
];

/** The path a user opens in an error, and a `pathname` outside one. */
export const kept = [new Error(`${fileURLToPath(file)}: no object of scripts`), file.pathname === "/", `at ${file.pathname}`];
