// The testing gate: the package's testing helpers (`ts/testing/`, served as their source, never
// built into `dist/`, for the tests of the packages that drive this one) are exported
// exactly as listed here, so that a new one is a decision of this file, never an accident. It
// reads the manifest's subpaths, which xtask's `testing_helpers_gate` ties to the modules they
// export: a module of a `testing/` only under `./testing/<its name>`, and nothing else there.
// Its run over the package is `test/testing.test.ts`. That only test code imports a testing
// helper is the shared policy's rule `poyetik/test-code-imports` (`@poyetik/config`'s
// `imports.ts`). Its lines quote a subpath as the manifest holds it: a control character in one
// is a form only a deliberate evasion writes, beyond it.

/** The testing helpers the manifest exports, each the module of `ts/testing/` of its name. */
export const TESTING_EXPORTS: readonly string[] = ["./testing/hand-made"];

/**
 * The problems of `exported`, the entries the manifest exports, in its order: one line for
 * each testing helper it exports that {@link TESTING_EXPORTS} does not list, and for each one
 * listed it does not export.
 */
export function testingExports(exported: readonly string[]): readonly string[] {
  const unlisted = exported
    .filter((entry) => `${entry}/`.startsWith("./testing/") && !TESTING_EXPORTS.includes(entry))
    .map((entry) => `the manifest exports the testing helper ${JSON.stringify(entry)}, which gates/testing.ts does not list: list it in TESTING_EXPORTS, or remove the export`);
  const missing = TESTING_EXPORTS.filter((entry) => !exported.includes(entry)).map(
    (entry) => `gates/testing.ts lists the testing helper ${JSON.stringify(entry)}, which the manifest does not export: export it, or remove it from TESTING_EXPORTS`,
  );
  return [...unlisted, ...missing];
}
