import { readFileSync } from "node:fs";
import { expect, test } from "vitest";

/** The modules other packages import, each with its exports at run time, which their README rows name. */
const SHARED_MODULES: readonly (readonly [string, Readonly<Record<string, unknown>>])[] = [
  ["one-line.ts", await import("../one-line.ts")],
  ["playwright.ts", await import("../playwright.ts")],
  ["manifest.ts", await import("../manifest.ts")],
  ["checkout.ts", await import("../checkout.ts")],
  ["matrix.ts", await import("../matrix.ts")],
];

/** The README's text, read as a user reads it. */
const README = readFileSync(new URL("../README.md", import.meta.url), "utf8");

test.each(SHARED_MODULES)("names every export of %s in its row of the README", (module, exports) => {
  const row = README.split("\n").find((line) => line.startsWith(`| \`${module}\` |`));
  expect(row).toBeDefined();
  // Each export in backquotes, alone or opening its signature (`oneLine(text, max)`).
  expect(Object.keys(exports).filter((name) => !new RegExp(`\`${name}[\`(]`, "u").test(row ?? ""))).toStrictEqual([]);
});
