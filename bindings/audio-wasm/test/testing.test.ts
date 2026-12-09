import { readdirSync, readFileSync } from "node:fs";
import { manifestExports } from "@poyetik/config/manifest";
import { expect, test } from "vitest";
import { specifiers, TESTING_DIRECTORY, TESTING_EXPORTS, testingExports, testingImports } from "../gates/testing.ts";

/** The package's directory, ending with `/`. */
const PACKAGE = new URL("../", import.meta.url);

/** Every TypeScript source of `ts/`, its path relative to the package. */
function shippedSources(): { readonly path: string; readonly text: string }[] {
  return readdirSync(new URL("ts/", PACKAGE), { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => `ts/${file.replaceAll("\\", "/")}`)
    .map((path) => ({ path, text: readFileSync(new URL(path, PACKAGE), "utf8") }));
}

test("no source of ts/ outside ts/testing imports a testing entry", () => {
  const sources = shippedSources();
  // The search finds what it reads: the testing entry itself, and the sources around it.
  expect(sources.map((source) => source.path)).toContain(`${TESTING_DIRECTORY}hand-made.ts`);
  expect(sources.map((source) => source.path)).toContain("ts/web.ts");
  expect(testingImports(sources)).toStrictEqual([]);
});

test("the manifest exports exactly the testing entries the gate lists", () => {
  const exported = manifestExports(PACKAGE);
  expect(exported).toContain("./web");
  expect(testingExports(exported)).toStrictEqual([]);
  expect(TESTING_EXPORTS).toStrictEqual(["./testing/hand-made"]);
});

test("reads every form of a module specifier from the syntax tree, with its line", () => {
  const text = [
    'import { a } from "./a.ts";',
    'import "./b.ts";',
    'export { c } from "./c.ts";',
    'export * from "./d.ts";',
    'type E = import("./e.ts").E;',
    'const f = await import("./f.ts");',
    'const g = require("./g.ts");',
    'import h = require("./h.ts");',
    // Not specifiers: a string, a call of another function, a computed import, a string
    // alone as a statement, and calls that name none.
    'const i = "./testing/i.ts"; load("./j.ts"); await import(name); "./k.ts"; require(); import();',
  ].join("\n");
  expect(specifiers({ path: "ts/x.ts", text })).toStrictEqual([
    { specifier: "./a.ts", line: 1 },
    { specifier: "./b.ts", line: 2 },
    { specifier: "./c.ts", line: 3 },
    { specifier: "./d.ts", line: 4 },
    { specifier: "./e.ts", line: 5 },
    { specifier: "./f.ts", line: 6 },
    { specifier: "./g.ts", line: 7 },
    { specifier: "./h.ts", line: 8 },
  ]);
});

test("refuses each import of a testing entry from outside ts/testing, by path or by the package's name, in every form", () => {
  const sources = [
    { path: "ts/web.ts", text: 'import { handMadeBytes } from "./testing/hand-made.ts";' },
    { path: "ts/worklet/processors.ts", text: 'export * from "../testing/hand-made.ts";' },
    { path: "ts/engine.ts", text: '\ntype M = import("@poyetik/audio-wasm/testing/hand-made").HandMade;' },
    { path: "ts/abi.ts", text: 'const m = await import("./testing/other.ts");' },
  ];
  expect(testingImports(sources)).toStrictEqual([
    'ts/web.ts:1: imports the testing entry "./testing/hand-made.ts", which only tests import',
    'ts/worklet/processors.ts:1: imports the testing entry "../testing/hand-made.ts", which only tests import',
    'ts/engine.ts:2: imports the testing entry "@poyetik/audio-wasm/testing/hand-made", which only tests import',
    'ts/abi.ts:1: imports the testing entry "./testing/other.ts", which only tests import',
  ]);
});

test("accepts what imports no testing entry, and a testing entry's own imports", () => {
  expect(
    testingImports([
      // The shipped modules among themselves, a package, a folder named like it elsewhere.
      { path: "ts/web.ts", text: 'import { a } from "./engine.ts"; import ts from "typescript"; import { b } from "./worklet/testing.ts"; import { j } from "testing/hand-made.ts";' },
      { path: "ts/worklet/processors.ts", text: 'import { c } from "../protocol.ts"; import { d } from "./testing/e.ts";' },
      // A package of another name, and a path that leaves ts/ before it reaches a testing folder.
      { path: "ts/hash.ts", text: 'import { f } from "@poyetik/audio-wasm/web"; import { g } from "../testing/h.ts";' },
      // A testing entry imports the shipped modules, and the other testing entries.
      { path: "ts/testing/hand-made.ts", text: 'import { ABI_VERSION } from "../abi.ts"; import { i } from "./other.ts";' },
    ]),
  ).toStrictEqual([]);
});

test("refuses a testing entry exported unlisted, and one listed that the manifest does not export", () => {
  expect(testingExports(["./web", "./testing/hand-made", "./testing/other", "./testing/*"])).toStrictEqual([
    'the manifest exports the testing entry "./testing/other", which gates/testing.ts does not list',
    'the manifest exports the testing entry "./testing/*", which gates/testing.ts does not list',
  ]);
  expect(testingExports(["./web", "./testing"])).toStrictEqual(['the manifest does not export the testing entry "./testing/hand-made", which gates/testing.ts lists']);
});
