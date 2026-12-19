import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { expect, onTestFinished, test } from "vitest";
import { MANIFEST, manifestExports, manifestScripts } from "../manifest.ts";

/**
 * A directory holding a manifest whose text is `text`, removed when the test ends, under `below`
 * (a name of a subdirectory, none by default); its URL, ending with `/`, and the manifest's path.
 */
function packageWith(text: string, below = ""): { readonly directory: URL; readonly file: string } {
  const top = mkdtempSync(path.join(tmpdir(), "poyetik-manifest-"));
  onTestFinished(() => {
    rmSync(top, { recursive: true, force: true });
  });
  const dir = path.join(top, below);
  mkdirSync(dir, { recursive: true });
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
    expect(() => manifestScripts(scriptless.directory), text).toThrow(new Error(`${scriptless.file}: no object of scripts`));
  }
  const { directory, file } = packageWith('{"scripts": {"test": "vitest run", "lint": 1}}');
  expect(() => manifestScripts(directory)).toThrow(new Error(`${file}: the script lint is no string`));
});

test("refuses a manifest that is no JSON, and a package without one, naming the file, the error of the parse or the read its cause", () => {
  const { directory, file } = packageWith("{");
  expect(thrown(() => manifestScripts(directory))).toStrictEqual(new Error(`${file}: no JSON`, { cause: thrown(() => JSON.parse("{")) }));
  const missing = new URL("missing/", directory);
  const absent = new URL(MANIFEST, missing);
  expect(thrown(() => manifestScripts(missing))).toStrictEqual(new Error(`${fileURLToPath(absent)}: cannot be read`, { cause: thrown(() => readFileSync(absent)) }));
});

test("refuses a manifest opened by a byte order mark as no JSON, the mark kept for the parse, naming the file", () => {
  const { directory, file } = packageWith("\uFEFF{}");
  expect(readFileSync(file).subarray(0, 3)).toStrictEqual(Buffer.from([0xef, 0xbb, 0xbf]));
  for (const read of [manifestScripts, manifestExports]) {
    expect(thrown(() => read(directory))).toStrictEqual(new Error(`${file}: no JSON`, { cause: thrown(() => JSON.parse("\uFEFF{}")) }));
  }
});

test("decodes a manifest as UTF-8", () => {
  const { directory } = packageWith('{"scripts": {"echo": "echo \u00e9\u2192\u{1f3b5}"}}');
  expect(manifestScripts(directory)).toStrictEqual({ echo: "echo é→🎵" });
});

test("reads this package's own exports, in its manifest's order", () => {
  expect(manifestExports(new URL("../", import.meta.url))).toStrictEqual(["./tsconfig.base.json", "./checkout", "./collections", "./eslint", "./manifest", "./matrix", "./one-line", "./playwright"]);
});

test("hands out the names of a package's exports, in order, never what they point at, whatever its version", () => {
  const { directory } = packageWith('{"version": "0.32.1", "exports": {"./web": {"types": "./dist/web.d.ts"}, "./engine-*.wasm": "./dist/engine-*.wasm", ".": "./x.js"}}');
  expect(manifestExports(directory)).toStrictEqual(["./web", "./engine-*.wasm", "."]);
  expect(manifestExports(packageWith('{"exports": {}}').directory)).toStrictEqual([]);
});

test("reads each form Node reads as the one entry . as [\".\"]", () => {
  for (const exports of ['"./x.js"', '["./x.js"]', '{"types": "./x.d.ts", "default": "./x.js"}', '{"import": "./x.mjs", "require": "./x.cjs"}']) {
    expect(manifestExports(packageWith(`{"exports": ${exports}}`).directory), exports).toStrictEqual(["."]);
  }
});

test("refuses an object mixing subpaths and conditions, as Node does, in either order, naming the file", () => {
  for (const exports of ['{"./a": "./a.js", "default": "./x.js"}', '{"default": "./x.js", "./a": "./a.js"}']) {
    const mixed = packageWith(`{"exports": ${exports}}`);
    expect(() => manifestExports(mixed.directory), exports).toThrow(new Error(`${mixed.file}: exports mix subpaths and conditions`));
  }
});

test("refuses exports that are neither a string, an array nor an object, as Node does, naming the file", () => {
  for (const exports of ["0", "1", "true", "false"]) {
    const scalar = packageWith(`{"exports": ${exports}}`);
    expect(() => manifestExports(scalar.directory), exports).toThrow(new Error(`${scalar.file}: exports neither a string, an array nor an object`));
  }
});

test("refuses a manifest with no exports, naming the file", () => {
  for (const text of ['{"name": "x"}', '{"exports": null}', "null", "[]", '"exports"']) {
    const exportless = packageWith(text);
    expect(() => manifestExports(exportless.directory), text).toThrow(new Error(`${exportless.file}: no exports`));
  }
});

test("reads the exports through the same reader as the scripts, refusing what is no JSON and a missing file alike", () => {
  const { directory, file } = packageWith("{");
  expect(thrown(() => manifestExports(directory))).toStrictEqual(new Error(`${file}: no JSON`, { cause: thrown(() => JSON.parse("{")) }));
  const missing = new URL("missing/", directory);
  const absent = new URL(MANIFEST, missing);
  expect(thrown(() => manifestExports(missing))).toStrictEqual(new Error(`${fileURLToPath(absent)}: cannot be read`, { cause: thrown(() => readFileSync(absent)) }));
});

test("names the manifest by the path a user opens, under a directory whose name needs encoding in a URL", () => {
  const scriptless = packageWith('{"name": "x"}', "a b é");
  expect(() => manifestScripts(scriptless.directory)).toThrow(new Error(`${scriptless.file}: no object of scripts`));
  expect(() => manifestExports(scriptless.directory)).toThrow(new Error(`${scriptless.file}: no exports`));
  const missing = new URL("missing/", scriptless.directory);
  expect(() => manifestExports(missing)).toThrow(new Error(`${path.join(fileURLToPath(missing), MANIFEST)}: cannot be read`));
});

test("refuses a package directory whose URL does not end with /, naming it, before reading anything", () => {
  const { directory } = packageWith('{"scripts": {}, "exports": "./x.js"}', "a b é");
  const bare = new URL(directory.href.slice(0, -1));
  for (const read of [manifestScripts, manifestExports]) {
    expect(() => read(bare), read.name).toThrow(new Error(`${fileURLToPath(bare)}: a package's directory is a URL ending with /`));
  }
  // The same directory with its slash is read: the refusal is the slash's alone.
  expect([manifestScripts(directory), manifestExports(directory)]).toStrictEqual([{}, ["."]]);
});

test("refuses a manifest that is no UTF-8, naming the file, the decoder's error its cause", () => {
  const bytes = Uint8Array.of(0x7b, 0x22, 0xff, 0x22, 0x3a, 0x31, 0x7d);
  const { directory, file } = packageWith("");
  writeFileSync(file, bytes);
  expect(thrown(() => manifestScripts(directory))).toStrictEqual(
    new Error(`${file}: no UTF-8`, { cause: thrown(() => new TextDecoder("utf-8", { fatal: true }).decode(bytes)) }),
  );
});
