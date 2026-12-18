// The module imports.ts as Node loads it natively, as ESLint loads it through each package's
// configuration, handed to imports.test.ts by ESLint, which loads this configuration natively
// too: the copy the tests import, since they run under Node's own loader (imports.test.ts).
import * as imports from "../imports.ts";

/** A configuration holding the module as a plugin's field, which ESLint keeps as it is. */
export default [{ files: ["**/*.ts"], plugins: { native: { rules: {}, imports } } }];
