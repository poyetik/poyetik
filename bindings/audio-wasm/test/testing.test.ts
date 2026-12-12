import { fileURLToPath } from "node:url";
import { ESLint } from "eslint";
import { manifestExports } from "@poyetik/config/manifest";
import { expect, test } from "vitest";
import { testingExports } from "../gates/testing.ts";

/** The package's directory, ending with `/`. */
const PACKAGE = new URL("../", import.meta.url);

test("the shared policy refuses an import of a testing helper by a source of ts/, and lets test code import it", async () => {
  // This package's own configuration, as `pnpm lint` loads it: the rule is on here, never only
  // in the policy's fixtures.
  const eslint = new ESLint({ cwd: fileURLToPath(PACKAGE) });
  const text = 'import { handMadeBytes } from "./testing/hand-made.ts";\nexport { handMadeBytes };\n';
  const rules = async (file: string): Promise<readonly (string | null)[]> =>
    (await eslint.lintText(text, { filePath: fileURLToPath(new URL(file, PACKAGE)) })).flatMap((result) => result.messages.map((message) => message.ruleId));
  expect([await rules("ts/web.ts"), await rules("test/fixtures.ts")]).toStrictEqual([["poyetik/test-code-imports"], []]);
}, 60_000);

test("the manifest exports exactly the testing helpers the gate lists", () => {
  const exported = manifestExports(PACKAGE);
  expect(exported).toContain("./web");
  expect(testingExports(exported)).toStrictEqual([]);
});

test("refuses a testing helper exported unlisted, and one listed that the manifest does not export", () => {
  expect(testingExports(["./web", "./testing/hand-made", "./testing/other", "./testing/*"])).toStrictEqual([
    'the manifest exports the testing helper "./testing/other", which gates/testing.ts does not list: list it in TESTING_EXPORTS, or remove the export',
    'the manifest exports the testing helper "./testing/*", which gates/testing.ts does not list: list it in TESTING_EXPORTS, or remove the export',
  ]);
  // A barrel subpath is a testing helper too, as xtask's `testing_helpers_gate` reads it.
  expect(testingExports(["./web", "./testing", "./testing-x"])).toStrictEqual([
    'the manifest exports the testing helper "./testing", which gates/testing.ts does not list: list it in TESTING_EXPORTS, or remove the export',
    'gates/testing.ts lists the testing helper "./testing/hand-made", which the manifest does not export: export it, or remove it from TESTING_EXPORTS',
  ]);
});
