// The policy's rule of test code imports (CLAUDE.md, the testing policy): code that ships never
// imports test code, so that no page's bundle, no package's build and no tool carries a test's
// helper, fixture or hand-made module. Test code is what the policy names so (`TEST_FILES`,
// from which the matcher here is derived, never retyped); every file of it may import the rest
// of it, and so may the reviewed test-runner configurations that wire it (`RUNNER_CONFIGS` in
// eslint.ts).
//
// It reads every literal module reference a bundler or a runtime follows, on the TypeScript
// compiler's own syntax tree (`ts.createSourceFile`), never on ESLint's or on the text: the
// imports and re-exports, the import types, the calls of `import()` and `require()`, the
// `import x = require()` form, `new URL("…", import.meta.url)` and `import.meta.resolve("…")`.
// It leaves out, each for its reason: a triple-slash reference and a JSDoc `@import`, which
// carry types only and bring nothing into a build; a module named by a string computed at run
// time, such as the URL a caller gives `@poyetik/audio-wasm`'s `addProcessors`, which no
// reading of the source can know; and a literal given to `addModule` or `fetch` alone, a URL
// relative to the document that no bundler follows, which loads only what the site serves.
import type { Rule } from "eslint";
import ts from "typescript";

/** The rule's name in the policy's plugin, `poyetik/test-code-imports`. */
export const TEST_CODE_RULE = "test-code-imports";

/** What the rule says of `specifier`, a module reference of code that is no test code, which opens test code or may (a subpath import). */
export function testCodeMessage(specifier: string): string {
  return `Import test code only from test code (TEST_FILES): ${JSON.stringify(specifier)} opens test code, or is a subpath import whose target this rule cannot read; nothing that ships may carry test code.`;
}

/** A literal module reference of a source: what it names, and its literal in the syntax tree. */
export interface Reference {
  /** The module it names, as written. */
  readonly specifier: string;
  /** The string literal that writes it. */
  readonly node: ts.StringLiteralLike;
}

/** Whether `node` is `import.meta.<name>`. */
function importMeta(node: ts.Node, name: string): boolean {
  return (
    ts.isPropertyAccessExpression(node) &&
    node.name.text === name &&
    ts.isMetaProperty(node.expression) &&
    node.expression.keywordToken === ts.SyntaxKind.ImportKeyword &&
    node.expression.name.text === "meta"
  );
}

/** The literal that `node` writes a module with, when it is one of the references the rule reads; undefined otherwise. */
function referenced(node: ts.Node): ts.Node | undefined {
  if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) {
    return node.moduleSpecifier;
  }
  if (ts.isImportTypeNode(node)) {
    return ts.isLiteralTypeNode(node.argument) ? node.argument.literal : undefined;
  }
  if (ts.isExternalModuleReference(node)) {
    return node.expression;
  }
  if (ts.isCallExpression(node)) {
    const callee = node.expression;
    const loads = callee.kind === ts.SyntaxKind.ImportKeyword || (ts.isIdentifier(callee) && callee.text === "require") || importMeta(callee, "resolve");
    return loads ? node.arguments[0] : undefined;
  }
  if (ts.isNewExpression(node) && ts.isIdentifier(node.expression) && node.expression.text === "URL" && node.arguments !== undefined) {
    const [target, base] = node.arguments;
    return base !== undefined && importMeta(base, "url") ? target : undefined;
  }
  return undefined;
}

/** The literal module references of `source`, in the order of the text (see the module's doc for the forms). */
export function references(source: ts.SourceFile): readonly Reference[] {
  const found: Reference[] = [];
  const visit = (node: ts.Node): void => {
    const literal = referenced(node);
    if (literal !== undefined && ts.isStringLiteralLike(literal)) {
      found.push({ specifier: literal.text, node: literal });
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  return found;
}

/** What makes a path test code, derived from the policy's globs of test code. */
export interface TestCode {
  /** The directories whose contents are test code (`test`, from the glob of a test folder). */
  readonly directories: readonly string[];
  /** The markers of a test file's name (`test`, from the glob of a test file). */
  readonly markers: readonly string[];
}

/** A glob of a test folder, `**` `/<directory>/` `**`, capturing the directory. */
const DIRECTORY = /^\*\*\/([\w-]+)\/\*\*$/u;

/** A glob of a test file's name, `**` `/*.<marker>.*`, capturing the marker. */
const MARKER = /^\*\*\/\*\.([\w-]+)\.\*$/u;

/**
 * The directories and markers of `globs`, each a glob of a folder (two stars, a slash, the
 * directory, a slash, two stars) or of a file's name (two stars, a slash, a star, a dot, the
 * marker, a dot, a star), a directory or a marker a name of letters, digits, `-` and `_`.
 * @throws {Error} naming the first glob of any other form, which no reading of a path here
 * could follow.
 */
export function testCode(globs: readonly string[]): TestCode {
  const refused = globs.find((glob) => !DIRECTORY.test(glob) && !MARKER.test(glob));
  if (refused === undefined) {
    return { directories: captured(globs, DIRECTORY), markers: captured(globs, MARKER) };
  } else {
    throw new Error(`test code glob ${JSON.stringify(refused)}: neither **/<directory>/** nor **/*.<marker>.*`);
  }
}

/** What `pattern` captures in each of `globs` it matches, in their order. */
function captured(globs: readonly string[], pattern: RegExp): string[] {
  return globs.flatMap((glob) => pattern.exec(glob)?.slice(1) ?? []);
}

/**
 * The path a module reference opens, as segments, after its first: a relative one's `.` or
 * `..` (its other `..` segments kept, which name no test directory and no test file), or a
 * package's name (`name`, or the two segments of `@scope/name`), which names no test code
 * itself (`@playwright/test`); a query or a fragment (`?url`, `#x`) dropped first.
 */
function opened(specifier: string): readonly string[] {
  const bare = specifier.replace(/[?#].*/su, "");
  return bare.split("/").slice(bare.startsWith("@") ? 2 : 1);
}

/**
 * Whether `specifier` opens test code as `code` names it: a segment of its path is a test
 * directory (a barrel `./testing` included), or its last segment is a test file's name
 * (`a.test.ts`, or `a.test` written without its extension); or may open it unseen: a subpath
 * import (`#testing/a`), which a package's `imports` field maps where the rule cannot read,
 * refused whatever it names.
 */
export function opensTestCode(code: TestCode, specifier: string): boolean {
  const segments = opened(specifier);
  return (
    specifier.startsWith("#") ||
    segments.some((segment) => code.directories.includes(segment)) ||
    segments.slice(-1).some((name) => code.markers.some((marker) => name.includes(`.${marker}.`) || name.endsWith(`.${marker}`)))
  );
}

/** The rule, for test code as `globs` name it (the policy's `TEST_FILES`). */
export function testCodeRule(globs: readonly string[]): Rule.RuleModule {
  const code = testCode(globs);
  return {
    meta: { type: "problem", schema: [], docs: { description: "Import test code only from test code." } },
    create(context) {
      return {
        Program() {
          const text = context.sourceCode;
          // No script kind: the compiler takes it from the file's name, so that a `.tsx` file is read with its JSX.
          const source = ts.createSourceFile(context.filename, text.text, ts.ScriptTarget.Latest);
          for (const { specifier, node } of references(source)) {
            if (opensTestCode(code, specifier)) {
              const start = text.getLocFromIndex(node.getStart(source));
              const end = text.getLocFromIndex(node.getEnd());
              context.report({ loc: { start, end }, message: testCodeMessage(specifier) });
            }
          }
        },
      };
    },
  };
}
