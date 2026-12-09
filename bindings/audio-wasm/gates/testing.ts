// The testing gate: the package's testing entries (`ts/testing/`, built into `dist/` with the
// rest of `ts/` and exported for the tests of the packages that drive this one) stay apart
// from what the package ships to pages. No other source of `ts/` imports one, so that no
// page's bundle carries a hand-made module; and the manifest exports exactly the testing
// entries listed here, so that a new one is a decision of this file, never an accident. Its
// run over the package is `test/testing.test.ts`. A module named by a string computed at run
// time, which no source of the package writes, is beyond it.
import path from "node:path";
import ts from "typescript";

/** The directory of the package's testing entries, relative to the package. */
export const TESTING_DIRECTORY = "ts/testing/";

/** The testing entries the manifest exports, each the module of `ts/testing/` of its name. */
export const TESTING_EXPORTS: readonly string[] = ["./testing/hand-made"];

/** What a package specifier of a testing entry opens with (`@poyetik/audio-wasm/testing/…`). */
const TESTING_SPECIFIER = "@poyetik/audio-wasm/testing/";

/** A source of the package: its path relative to the package (`ts/web.ts`) and its text. */
export interface Source {
  /** Its path relative to the package, with `/` separators. */
  readonly path: string;
  /** Its text. */
  readonly text: string;
}

/**
 * The module specifiers `source` names, read from TypeScript's syntax tree, with the line of
 * each (from 1): its imports and re-exports (`import … from`, `import "…"`, `export … from`),
 * its import types (`import("…").T`), its calls of `import()` and of `require()` with a
 * literal, and its `import x = require("…")`.
 */
export function specifiers(source: Source): readonly { readonly specifier: string; readonly line: number }[] {
  const file = ts.createSourceFile(source.path, source.text, ts.ScriptTarget.Latest);
  const found: { specifier: string; line: number }[] = [];
  const add = (node: ts.Node | undefined): void => {
    if (node !== undefined && ts.isStringLiteralLike(node)) {
      found.push({ specifier: node.text, line: file.getLineAndCharacterOfPosition(node.getStart(file)).line + 1 });
    }
  };
  const visit = (node: ts.Node): void => {
    if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) {
      add(node.moduleSpecifier);
    } else if (ts.isImportTypeNode(node) && ts.isLiteralTypeNode(node.argument)) {
      add(node.argument.literal);
    } else if (ts.isCallExpression(node) && (node.expression.kind === ts.SyntaxKind.ImportKeyword || (ts.isIdentifier(node.expression) && node.expression.text === "require"))) {
      add(node.arguments[0]);
    } else if (ts.isExternalModuleReference(node)) {
      add(node.expression);
    }
    ts.forEachChild(node, visit);
  };
  visit(file);
  return found;
}

/** Whether `specifier`, named by the source at `from` (relative to the package), opens a testing entry. */
function opensTesting(from: string, specifier: string): boolean {
  if (specifier.startsWith(TESTING_SPECIFIER)) {
    return true;
  }
  if (!specifier.startsWith(".")) {
    return false;
  }
  const target = path.posix.normalize(path.posix.join(path.posix.dirname(from), specifier));
  return target.startsWith(TESTING_DIRECTORY);
}

/**
 * The problems of `sources`, the sources of `ts/` (each path relative to the package): one
 * line for each import of a testing entry by a source outside `ts/testing/`, by its path
 * from the source's own folder or by the package's name.
 */
export function testingImports(sources: readonly Source[]): readonly string[] {
  return sources
    .filter((source) => !source.path.startsWith(TESTING_DIRECTORY))
    .flatMap((source) =>
      specifiers(source)
        .filter(({ specifier }) => opensTesting(source.path, specifier))
        .map(({ specifier, line }) => `${source.path}:${String(line)}: imports the testing entry ${JSON.stringify(specifier)}, which only tests import`),
    );
}

/**
 * The problems of `exported`, the entries the manifest exports, in its order: one line for
 * each testing entry it exports that {@link TESTING_EXPORTS} does not list, and for each one
 * listed it does not export.
 */
export function testingExports(exported: readonly string[]): readonly string[] {
  const unlisted = exported
    .filter((entry) => entry.startsWith("./testing/") && !TESTING_EXPORTS.includes(entry))
    .map((entry) => `the manifest exports the testing entry ${JSON.stringify(entry)}, which gates/testing.ts does not list`);
  const missing = TESTING_EXPORTS.filter((entry) => !exported.includes(entry)).map(
    (entry) => `the manifest does not export the testing entry ${JSON.stringify(entry)}, which gates/testing.ts lists`,
  );
  return [...unlisted, ...missing];
}
