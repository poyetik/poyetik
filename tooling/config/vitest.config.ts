import { configDefaults, defineConfig } from "vitest/config";

// 100% everywhere: CI fails on any regression. Typed linting starts a TypeScript project
// per run: the policy test lints every fixture in one run, and may take a few seconds.
export default defineConfig({
  test: {
    // The tests run under Node's own loader, as ESLint loads the policy in every package: the
    // modules they import are the ones that ship, one copy each, and the coverage reads Node's
    // own text. Vite's module runner gave them a second, transformed copy, whose text the
    // coverage read the shipped copy's ranges against (#24 step 286).
    experimental: { viteModuleRunner: false },
    // Refuse `.only` locally too: Vitest allows it unless `CI` is set (see test/runner.test.ts).
    allowOnly: false,
    include: ["test/**/*.test.ts"],
    // The lint policy's fixtures are files to lint, named as test code on purpose (a sleep in a
    // `.test.ts` file), never tests to run.
    exclude: [...configDefaults.exclude, "test/policy/**"],
    testTimeout: 60_000,
    coverage: {
      provider: "v8",
      include: ["eslint.ts", "gates.ts", "imports.ts", "inferred.ts", "manifest.ts", "one-line.ts", "playwright.ts"],
      reporter: ["text", "json-summary", "html"],
      thresholds: { lines: 100, branches: 100, functions: 100, statements: 100 },
    },
  },
});
