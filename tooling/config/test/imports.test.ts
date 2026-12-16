import path from "node:path";
import { ESLint, Linter, type Rule } from "eslint";
import ts from "typescript";
import tseslint from "typescript-eslint";
import { describe, expect, test } from "vitest";
import * as imported from "../imports.ts";

/** The test code of a package, as the policy names it (`TEST_FILES`), written here apart from it. */
const GLOBS = ["**/test/**", "**/testing/**", "**/e2e/**", "**/*.test.*", "**/*.spec.*"];

/** Whether `value` is a copy of the module imports.ts: each of its exports, of its kind. */
function isImports(value: unknown): value is typeof imported {
  const functions = ["opensTestCode", "references", "testCode", "testCodeMessage", "testCodeRule"];
  return (
    typeof value === "object" &&
    value !== null &&
    Reflect.get(value, "TEST_CODE_RULE") === "test-code-imports" &&
    functions.filter((name) => typeof Reflect.get(value, name) !== "function").length === 0
  );
}

/** The field `name` of the plugin `plugin` in `config`, as ESLint resolved it, or undefined. */
function pluginField(config: unknown, plugin: string, name: string): unknown {
  const plugins: unknown = typeof config === "object" && config !== null ? Reflect.get(config, "plugins") : undefined;
  const entry: unknown = typeof plugins === "object" && plugins !== null ? Reflect.get(plugins, plugin) : undefined;
  return typeof entry === "object" && entry !== null ? Reflect.get(entry, name) : undefined;
}

/**
 * The module as Node loads it natively, as ESLint does through each package's configuration:
 * the copy every package lints with, which ESLint hands over through `native.config.js`. The
 * coverage of this package merges this copy and the one Vite gives the tests by their file,
 * and reads the ranges of the native copy against the text of Vite's (observed on 2026-12-12
 * under vitest 5.1.0, from V8's raw coverage: a function the native copy never ran, in the
 * processes of other tests that only build the policy, counted as unrun code of Vite's copy);
 * so every test here runs both copies through each of its cases, and each is measured whole
 * (as `inferred.test.ts` does for its rule).
 */
const native: unknown = pluginField(
  await new ESLint({ cwd: path.join(import.meta.dirname, ".."), overrideConfigFile: path.join(import.meta.dirname, "native.config.js") }).calculateConfigForFile("x.ts"),
  "native",
  "imports",
);
if (!isImports(native)) {
  throw new Error("native.config.js holds no copy of imports.ts");
}

/** Both copies of the module, each named. */
const COPIES = [
  ["imported", imported],
  ["native", native],
] as const;

/** The module references `copy` reads in `text`, read as the file `x.ts`, each with its line (from 1). */
function read(copy: typeof imported, text: string): readonly { readonly specifier: string; readonly line: number }[] {
  const source = ts.createSourceFile("x.ts", text, ts.ScriptTarget.Latest, true);
  return copy.references(source).map(({ specifier, node }) => ({ specifier, line: source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1 }));
}

/** What `rule` reports in `text`, the file `file`: each report's rule, message and place. */
function reported(rule: Rule.RuleModule, text: string, file = "x.tsx"): readonly object[] {
  const linter = new Linter({ configType: "flat" });
  const config: Linter.Config = {
    files: ["**/*.ts", "**/*.tsx"],
    languageOptions: { parser: tseslint.parser },
    plugins: { poyetik: { rules: { [imported.TEST_CODE_RULE]: rule } } },
    rules: { [`poyetik/${imported.TEST_CODE_RULE}`]: "error" },
  };
  return linter.verify(text, config, file).map(({ ruleId, message, line, column, endLine, endColumn }) => ({ ruleId, message, line, column, endLine, endColumn }));
}

test("requires a copy of its own, apart from the one the tests import", () => {
  expect(native).not.toBe(imported);
});

describe.each(COPIES)("the %s copy", (_name, copy) => {
  test("reads every literal module reference a bundler or a runtime follows, from the syntax tree, with its line", () => {
    const text = [
      'import { a } from "./a.ts";',
      'import "./b.ts";',
      'export { c } from "./c.ts";',
      'export * from "./d.ts";',
      'type E = import("./e.ts").E;',
      'const f = await import("./f.ts");',
      'const g = require("./g.ts");',
      'import h = require("./h.ts");',
      'const l = new URL("./l.ts", import.meta.url);',
      'const m = import.meta.resolve("./m.ts");',
      // Not references: a string, a call of another function, a computed import, a string alone
      // as a statement, calls that name none, and each condition of the two URL forms broken
      // alone: another base, a computed target, another meta property, another callee, a call
      // of URL without new, a resolve that is not import.meta's, a URL with no base, and the
      // meta properties that are not import.meta (new.target, a phase import's, and new.meta,
      // which the compiler reads as one while it refuses it).
      'const i = "./testing/i.ts"; load("./j.ts"); await import(name); "./k.ts"; require(); import();',
      'new URL("./n.ts", base); new URL(name, import.meta.url); new URL("./o.ts", import.meta.dirname); new Link("./p.ts", import.meta.url);',
      'URL("./q.ts"); resolve("./r.ts"); meta.resolve("./s.ts"); import.meta.url("./t.ts"); new URL("./u.ts"); new URL;',
      'function v() { new URL("./v.ts", new.target.url); } new URL("./w.ts", import.source.url); import.defer.resolve("./x.ts");',
      'function y() { new URL("./y.ts", new.meta.url); }',
    ].join("\n");
    expect(read(copy, text)).toStrictEqual([
      { specifier: "./a.ts", line: 1 },
      { specifier: "./b.ts", line: 2 },
      { specifier: "./c.ts", line: 3 },
      { specifier: "./d.ts", line: 4 },
      { specifier: "./e.ts", line: 5 },
      { specifier: "./f.ts", line: 6 },
      { specifier: "./g.ts", line: 7 },
      { specifier: "./h.ts", line: 8 },
      { specifier: "./l.ts", line: 9 },
      { specifier: "./m.ts", line: 10 },
    ]);
  });
  test("reads an import type only when it names a module by a literal", () => {
    expect(read(copy, "type A = import(B).C;")).toStrictEqual([]);
  });

  describe("test code, derived from the policy's globs", () => {
    test("reads each glob of a folder as a directory, each glob of a file's name as a marker, in their order", () => {
      expect(copy.testCode(GLOBS)).toStrictEqual({ directories: ["test", "testing", "e2e"], markers: ["test", "spec"] });
      expect(copy.testCode([])).toStrictEqual({ directories: [], markers: [] });
    });

    test("refuses a glob of any other form, naming it", () => {
      for (const glob of ["**/*.ts", "test/**", "**/test", "**/te st/**", "**/*.test", "*.test.*", "**/test/**/", " **/test/**", "**/*.a.b.*", "x**/*.test.*", "**/*.test.*/"]) {
        expect(() => copy.testCode(["**/test/**", glob]), glob).toThrow(new Error(`test code glob ${JSON.stringify(glob)}: neither **/<directory>/** nor **/*.<marker>.*`));
      }
    });
  });

  describe("what opens test code", () => {
    const code = copy.testCode(GLOBS);

    test("a path through a test folder, relative or a package's subpath, in every folder the globs name", () => {
      for (const specifier of [
        "./test/a.ts",
        "../test/b.ts",
        "./testing/c.ts",
        "../../e2e/d.ts",
        "./src/testing/deep/e.ts",
        // A barrel: the folder itself.
        "./testing",
        "../e2e/",
        "@poyetik/x/testing/f",
        "@poyetik/x/test/g.ts",
        "y/e2e/h.ts",
        "y/testing",
        // A query or a fragment, dropped.
        "@poyetik/x/testing?url",
        "./testing/i.ts?worker",
        "./test/j.ts#k",
      ]) {
        expect(copy.opensTestCode(code, specifier), specifier).toBe(true);
      }
    });

    test("a test file by its marker, with or without its extension, relative or a package's subpath", () => {
      for (const specifier of ["./a.test.ts", "../b.spec.tsx", "./c.test", "./d.spec", "@poyetik/x/e.test.ts", "y/f.spec", "./g.test.ts?url"]) {
        expect(copy.opensTestCode(code, specifier), specifier).toBe(true);
      }
    });

    test("nothing else: a name that only holds a test word, a package named so, a marker elsewhere than a file's name", () => {
      for (const specifier of [
        "./worklet/testing.ts",
        "./protest/a.ts",
        "../tests/b.ts",
        "./attest.ts",
        "./latest.ts",
        "./test-utils.ts",
        "./c.testing.ts",
        "./d.tests",
        "./e.test.d/f.ts",
        // A package's own name opens none of its subpaths.
        "@playwright/test",
        "@testing-library/react",
        "testing",
        "test",
        "e2e",
        "vitest/config",
        "node:test",
        "@poyetik/x",
        "@poyetik/x/web",
        // The test folder only in a query or a fragment.
        "./a.ts?test/x",
        "./a.ts#testing/",
        "",
        ".",
        "..",
      ]) {
        expect(copy.opensTestCode(code, specifier), specifier).toBe(false);
      }
    });

    test("a subpath import, whatever it names, since a package's imports field maps it where the rule cannot read", () => {
      for (const specifier of ["#testing/hand-made", "#internal", "#a/b.ts", "#"]) {
        expect(copy.opensTestCode(code, specifier), specifier).toBe(true);
      }
    });

    test("follows the globs it is given, never a fixed list", () => {
      const other = copy.testCode(["**/fixtures/**", "**/*.bench.*"]);
      expect(["./fixtures/a.ts", "./b.bench.ts", "./test/c.ts", "./d.test.ts"].map((specifier) => copy.opensTestCode(other, specifier))).toStrictEqual([true, true, false, false]);
    });
  });

  describe("the rule", () => {
    test("is a problem, taking no option, described", () => {
      expect(copy.testCodeRule(GLOBS).meta).toStrictEqual({ type: "problem", schema: [], docs: { description: "Import test code only from test code." } });
    });

    test("reports each reference that opens test code on its literal, from its first column to its last, and only those", () => {
      const text = ['import { a } from "./a.ts";', 'const b = <div>{await import(', '  "../testing/b.ts")}</div>;', 'export * from "./c.test";'].join("\n");
      const expected = [
        { ruleId: "poyetik/test-code-imports", message: 'Import test code only from test code (TEST_FILES): "../testing/b.ts" opens test code, or is a subpath import whose target this rule cannot read; nothing that ships may carry test code.', line: 3, column: 3, endLine: 3, endColumn: 20 },
        { ruleId: "poyetik/test-code-imports", message: 'Import test code only from test code (TEST_FILES): "./c.test" opens test code, or is a subpath import whose target this rule cannot read; nothing that ships may carry test code.', line: 4, column: 15, endLine: 4, endColumn: 25 },
      ];
      expect(reported(copy.testCodeRule(GLOBS), text)).toStrictEqual(expected);
    });

    test("reports a subpath import, whose target it cannot read", () => {
      expect(reported(copy.testCodeRule(GLOBS), 'export * from "#d";')).toStrictEqual([
        { ruleId: "poyetik/test-code-imports", message: 'Import test code only from test code (TEST_FILES): "#d" opens test code, or is a subpath import whose target this rule cannot read; nothing that ships may carry test code.', line: 1, column: 15, endLine: 1, endColumn: 19 },
      ]);
    });
  });
});
