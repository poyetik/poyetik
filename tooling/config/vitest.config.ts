import { configDefaults, defineConfig } from "vitest/config";

// 100% everywhere: CI fails on any regression. Typed linting starts a TypeScript project
// per run: the policy test lints every fixture in one run, and may take a few seconds.
export default defineConfig({
  test: {
    // The tests run under Node's own loader, as ESLint loads the policy in every package: the
    // modules they import are the ones that ship, one copy each, and the coverage reads the
    // text Node runs. A second copy, transformed by Vite's module runner, would have its ranges
    // and the shipped copy's merged by their file onto one text, which miscounts branches
    // (#24 step 286). The option is vitest 5.1.0's (`experimental`), and needs Node's module
    // hooks (22.15) and its type stripping (22.18); test/imports.test.ts and
    // test/inferred.test.ts fail if the tests and ESLint load two copies.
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
      include: ["checkout.ts", "collections.ts", "eslint.ts", "gates.ts", "imports.ts", "inferred.ts", "manifest.ts", "matrix.ts", "one-line.ts", "playwright.ts"],
      reporter: ["text", "json-summary", "html"],
      thresholds: { lines: 100, branches: 100, functions: 100, statements: 100 },
    },
  },
});
