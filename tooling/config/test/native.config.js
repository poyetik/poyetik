// The module imports.ts as Node loads it natively, as ESLint loads it through each package's
// configuration, handed to imports.test.ts by ESLint, which loads this configuration natively
// too: the tests run every case through this copy as well as through the one Vite gives them,
// since the coverage of this package merges the two copies by their file (imports.test.ts).
import * as imports from "../imports.ts";

/** A configuration holding the module as a plugin's field, which ESLint keeps as it is. */
export default [{ files: ["**/*.ts"], plugins: { native: { rules: {}, imports } } }];
