import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { expect, onTestFinished, test } from "vitest";
import { MANIFEST, manifestExports, manifestScripts } from "../manifest.ts";

/** A directory holding a manifest whose text is `text`, removed when the test ends; its URL, ending with `/`. */
function packageWith(text: string): { readonly directory: URL; readonly file: string } {
  const dir = mkdtempSync(path.join(tmpdir(), "poyetik-manifest-"));
  onTestFinished(() => {
    rmSync(dir, { recursive: true, force: true });
  });
  const file = path.join(dir, MANIFEST);
  writeFileSync(file, text);
  return { directory: pathToFileURL(`${dir}/`), file };
}

/** What `run` throws, or undefined when it returns. */
function thrown(run: () => unknown): unknown {
  try {
    run();
  } catch (error) {
    return error;
  }
  return undefined;
}

test("reads the file npm and pnpm read: this package's own scripts", () => {
  expect(manifestScripts(new URL("../", import.meta.url))["lint"]).toBe("eslint . --max-warnings 0");
});

test("hands out the scripts of a package's manifest, by name, whatever its version", () => {
  const { directory } = packageWith('{"name": "x", "version": "0.32.1", "scripts": {"test": "vitest run", "lint": "eslint ."}}');
  expect(manifestScripts(directory)).toStrictEqual({ test: "vitest run", lint: "eslint ." });
  expect(manifestScripts(packageWith('{"scripts": {}}').directory)).toStrictEqual({});
});

test("refuses a manifest with no object of scripts, or a script that is no string, naming the file", () => {
  for (const text of ['{"name": "x"}', '{"scripts": null}', '{"scripts": ["test"]}', '{"scripts": "vitest run"}', "null", "[]", '"scripts"']) {
    const scriptless = packageWith(text);
    expect(() => manifestScripts(scriptless.directory), text).toThrow(new Error(`${pathToFileURL(scriptless.file).pathname}: no object of scripts`));
  }
  const { directory, file } = packageWith('{"scripts": {"test": "vitest run", "lint": 1}}');
  expect(() => manifestScripts(directory)).toThrow(new Error(`${pathToFileURL(file).pathname}: the script lint is no string`));
});

test("refuses a manifest that is no JSON, and a package without one, naming the file, the error of the parse or the read its cause", () => {
  const { directory, file } = packageWith("{");
  expect(thrown(() => manifestScripts(directory))).toStrictEqual(new Error(`${pathToFileURL(file).pathname}: no JSON`, { cause: thrown(() => JSON.parse("{")) }));
  const missing = new URL("missing/", directory);
  const absent = new URL(MANIFEST, missing);
  expect(thrown(() => manifestScripts(missing))).toStrictEqual(new Error(`${absent.pathname}: cannot be read`, { cause: thrown(() => readFileSync(absent)) }));
});

test("decodes a manifest as UTF-8", () => {
  const { directory } = packageWith('{"scripts": {"echo": "echo \u00e9\u2192\u{1f3b5}"}}');
  expect(manifestScripts(directory)).toStrictEqual({ echo: "echo é→🎵" });
});

test("reads this package's own exports, in its manifest's order", () => {
  expect(manifestExports(new URL("../", import.meta.url))).toStrictEqual(["./tsconfig.base.json", "./eslint", "./manifest", "./one-line", "./playwright"]);
});

test("hands out the names of a package's exports, in order, never what they point at, whatever its version", () => {
  const { directory } = packageWith('{"version": "0.32.1", "exports": {"./web": {"types": "./dist/web.d.ts"}, "./engine-*.wasm": "./dist/engine-*.wasm", ".": "./x.js"}}');
  expect(manifestExports(directory)).toStrictEqual(["./web", "./engine-*.wasm", "."]);
  expect(manifestExports(packageWith('{"exports": {}}').directory)).toStrictEqual([]);
});

test("refuses a manifest with no object of exports, one entry given as a string included, naming the file", () => {
  for (const text of ['{"name": "x"}', '{"exports": null}', '{"exports": ["./web"]}', '{"exports": "./x.js"}', "null", "[]", '"exports"']) {
    const exportless = packageWith(text);
    expect(() => manifestExports(exportless.directory), text).toThrow(new Error(`${pathToFileURL(exportless.file).pathname}: no object of exports`));
  }
});

test("reads the exports through the same reader as the scripts, refusing what is no JSON and a missing file alike", () => {
  const { directory, file } = packageWith("{");
  expect(thrown(() => manifestExports(directory))).toStrictEqual(new Error(`${pathToFileURL(file).pathname}: no JSON`, { cause: thrown(() => JSON.parse("{")) }));
  const missing = new URL("missing/", directory);
  const absent = new URL(MANIFEST, missing);
  expect(thrown(() => manifestExports(missing))).toStrictEqual(new Error(`${absent.pathname}: cannot be read`, { cause: thrown(() => readFileSync(absent)) }));
});
