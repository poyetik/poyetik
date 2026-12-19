import { existsSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { expect, onTestFinished, test } from "vitest";
import { CHECKOUT_MARKER, checkoutRoot, inCheckout } from "../checkout.ts";

/** A scratch folder, removed when the test ends: its URL, ending with `/`. */
function scratch(): URL {
  const top = mkdtempSync(path.join(tmpdir(), "poyetik-checkout-"));
  onTestFinished(() => {
    rmSync(top, { recursive: true, force: true });
  });
  return pathToFileURL(`${top}/`);
}

/** Writes `text` at `relative` under `base`, its folders made. */
function put(base: URL, relative: string, text = ""): void {
  const file = fileURLToPath(new URL(relative, base));
  mkdirSync(path.dirname(file), { recursive: true });
  writeFileSync(file, text);
}

test("names the file only a checkout's root holds: pnpm's workspace", () => {
  expect(CHECKOUT_MARKER).toBe("pnpm-workspace.yaml");
});

test("finds the root of this checkout from this file, and a file of it from there", () => {
  // From wherever the tests run (Stryker's copy sits deeper in the checkout): the root holds the
  // marker and this file is under it.
  const root = checkoutRoot(new URL(import.meta.url));
  expect([existsSync(new URL(CHECKOUT_MARKER, root)), import.meta.url.startsWith(root.href)]).toStrictEqual([true, true]);
  expect(inCheckout("conformance/test-matrix.json", new URL(import.meta.url)).href).toBe(new URL("conformance/test-matrix.json", root).href);
});

test("takes the nearest checkout above, never a file of an outer one", () => {
  const outer = scratch();
  put(outer, CHECKOUT_MARKER);
  put(outer, "only-outside.txt");
  put(outer, "inner/pnpm-workspace.yaml");
  put(outer, "inner/a/b/here.ts");
  const from = new URL("inner/a/b/here.ts", outer);
  expect(checkoutRoot(from).href).toBe(new URL("inner/", outer).href);
  expect(() => inCheckout("only-outside.txt", from)).toThrow(new Error(`only-outside.txt not found in the checkout at ${fileURLToPath(new URL("inner/", outer))}`));
  // From a folder (a URL ending with /) as from a file.
  expect(checkoutRoot(new URL("inner/a/", outer)).href).toBe(new URL("inner/", outer).href);
  // The root itself.
  expect(checkoutRoot(new URL("inner/", outer)).href).toBe(new URL("inner/", outer).href);
});

test("reads a folder of the checkout as a URL ending with /", () => {
  const base = scratch();
  put(base, CHECKOUT_MARKER);
  put(base, "conformance/patches/a.json");
  expect(inCheckout("conformance/patches/", new URL("x.ts", base)).href).toBe(new URL("conformance/patches/", base).href);
});

test("follows a link to a checkout's file as the file it names", () => {
  const base = scratch();
  put(base, CHECKOUT_MARKER);
  put(base, "real.txt", "x");
  symlinkSync(fileURLToPath(new URL("real.txt", base)), fileURLToPath(new URL("linked.txt", base)));
  expect(inCheckout("linked.txt", new URL("x.ts", base)).href).toBe(new URL("linked.txt", base).href);
});

test("refuses a file outside every checkout, naming where it looked from as a user opens it", () => {
  const base = scratch();
  put(base, "a é/x.ts");
  const from = new URL("a%20%C3%A9/x.ts", base);
  const refusal = new Error(`no checkout (${CHECKOUT_MARKER}) holds ${fileURLToPath(from)}`);
  expect(() => checkoutRoot(from)).toThrow(refusal);
  expect(() => inCheckout("any.txt", from)).toThrow(refusal);
});

test("stops at the root of the file system, a Windows drive's included", () => {
  for (const root of ["file:///", "file:///C:/", "file:///C:/Users/nobody/"]) {
    expect(() => checkoutRoot(new URL(root)), root).toThrow(new Error(`no checkout (pnpm-workspace.yaml) holds ${fileURLToPath(new URL(root))}`));
  }
});

test("takes the folder of a file of the root itself as the root, a URL ending with /", () => {
  const root = scratch();
  writeFileSync(new URL(CHECKOUT_MARKER, root), "");
  expect(checkoutRoot(new URL("vitest.config.ts", root)).href).toBe(root.href);
});
