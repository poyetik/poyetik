import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { ESLint, type Linter } from "eslint";
import jsdoc from "eslint-plugin-jsdoc";
import ts from "typescript";
import tseslint from "typescript-eslint";
import { expect, test } from "vitest";
import { AUDIO_CLOCK_READERS, JSDOC_CONTEXTS, MANIFEST_READERS, MODULE_DRIVERS, RAW_HTML_SINKS, RULES, RUNTIME_MESSAGES, TEST_FILES, TIMED_WAITS, strict } from "../eslint.ts";

/** The fixtures of the linting policy: each file but `clean.ts` breaks one rule. */
const POLICY = path.join(import.meta.dirname, "policy");

/** The fixtures of the compiler settings: each file breaks one setting of the base tsconfig. */
const COMPILER = path.join(import.meta.dirname, "compiler");

/** Why a sleep is refused, as the policy says it. */
const SLEEP = "Wait for what the test needs (a poll, an event, the next recorded repaint), never for a time (CLAUDE.md: tests are deterministic).";

/** Why `fetch` is refused, as the policy says it. */
const FETCH = "Fetch through the package's checked helper (its fetch.ts), which refuses a response that is not 2xx and names the URL.";

/** Why a clock is refused, as the policy says it. */
const CLOCK = "Read no clock (CLAUDE.md: tests are deterministic): only the files of CLOCK_READERS read one.";

/** The test code of a package, as the policy names it. */
const TESTS = ["**/test/**", "**/testing/**", "**/e2e/**", "**/*.test.*", "**/*.spec.*"];

/** Errors, not warnings: a warning would let the check pass. */
const ERROR = 2;

/** Whether a rule entry of the policy turns its rule off. */
function isOff(entry: Linter.RuleEntry | undefined): boolean {
  const severity = Array.isArray(entry) ? entry[0] : entry;
  return severity === "off" || severity === 0;
}

test("each rule of the policy rejects what it forbids, and only that", async () => {
  const eslint = new ESLint({ cwd: POLICY, overrideConfigFile: true, overrideConfig: strict(POLICY, ["ignored.ts"]) });
  // Every fixture, in any folder, by glob: a fixture added anywhere is linted, and the strict
  // map below names every file, so that one never linted or one added unlisted fails here.
  const results = await eslint.lintFiles(["**/*.ts", "**/*.tsx"]);
  const reported = Object.fromEntries(
    results.map((result) => [
      // Its path from the fixtures, without `.ts`: files of the same name apart.
      path.relative(POLICY, result.filePath).replace(/\.tsx?$/u, ""),
      result.messages.map((message) => message.ruleId ?? "inline").sort(),
    ]),
  );
  const assertions = "@typescript-eslint/consistent-type-assertions";
  const boolean = "@typescript-eslint/strict-boolean-expressions";
  const exhaustive = "@typescript-eslint/switch-exhaustiveness-check";
  const tsComment = "@typescript-eslint/ban-ts-comment";
  const boundary = "@typescript-eslint/explicit-module-boundary-types";
  const documented = "jsdoc/require-jsdoc";
  // Every rule the policy sets, unless it turns it off, is broken by some fixture: a rule
  // added without one, or removed from the policy, fails here or below.
  const broken = new Set(Object.values(reported).flat());
  expect(Object.keys(RULES).filter((rule) => !isOff(RULES[rule]) && !broken.has(rule))).toStrictEqual([]);
  expect(reported).toStrictEqual({
    clean: [],
    types: [],
    assertion: [assertions, "@typescript-eslint/no-unsafe-type-assertion"],
    "non-null": ["@typescript-eslint/no-non-null-assertion"],
    "explicit-any": [boundary, "@typescript-eslint/no-explicit-any"],
    "nested/deeper/explicit-any-nested": [boundary, "@typescript-eslint/no-explicit-any"],
    "rest-any": ["@typescript-eslint/no-explicit-any"],
    "ts-ignore": [tsComment],
    "ts-expect-error": [tsComment],
    "ts-nocheck": [tsComment],
    "string-condition": [boolean],
    "number-condition": [boolean],
    "nullable-object-condition": [boolean],
    "switch-union": [exhaustive],
    "switch-non-union": [exhaustive],
    "boundary-types": [boundary],
    enum: ["no-restricted-syntax"],
    global: ["no-restricted-syntax"],
    "type-import": ["@typescript-eslint/consistent-type-imports"],
    // Only inline type specifiers: the import itself stays, as a side effect.
    "inline-type-import": ["@typescript-eslint/no-import-type-side-effects"],
    "mutable-field": ["@typescript-eslint/prefer-readonly"],
    "undocumented-function": [documented],
    "undocumented-exported-const": [documented],
    "undocumented-module-const": [documented],
    "undocumented-type": [documented],
    "undocumented-interface": [documented],
    "undocumented-class": [documented],
    // The property, the getter, the setter and the method; not the constructor (see clean.ts).
    "undocumented-class-members": [documented, documented, documented, documented],
    // A property and a method signature, as members of a class; the members of an inline
    // object type (clean.ts) are not items.
    "undocumented-interface-member": [documented, documented],
    // A constant declared inside a module declaration, as at the top level.
    "undocumented-module-member.d": [documented],
    "empty-description": ["jsdoc/require-description"],
    // The inline comment does not silence the rule, and is reported itself.
    "loose-equality": ["eqeqeq", "inline"],
    "param-mutation": ["no-param-reassign"],
    "param-reassign": ["no-param-reassign"],
    "let-never-reassigned": ["prefer-const"],
    "short-name": ["id-length"],
    uninferred: ["poyetik/inferred-type-parameters"],
    // Code that is no test code opening test code, once in each form; what only looks like
    // it, accepted; and test code opening test code, accepted (imports.ts).
    "test-code-imports": Array<string>(7).fill("poyetik/test-code-imports"),
    "test-code-near-misses": [],
    "testing/test-code-imports": [],
    shadow: ["@typescript-eslint/no-shadow"],
    // A local and a parameter named as a global, URL and window (builtinGlobals).
    "shadow-global": Array<string>(2).fill("@typescript-eslint/no-shadow"),
    var: ["no-var"],
    "with-resolvers": ["no-restricted-properties"],
    // The global, then through globalThis, window and self; the checked helper (fetch.ts) may call it.
    "bare-fetch": Array<string>(4).fill("no-restricted-globals"),
    fetch: [],
    // In test code (TEST_FILES: a test or end-to-end folder, a test or spec file), the timers
    // of a sleep, bare and through each global object, but a test's own timeout and a timer
    // named in a string; code that is no test may run a timer; a reviewed timed wait
    // (TIMED_WAITS) may, never `fetch`; a fetch helper in test code may fetch, never sleep.
    "e2e/sleeps": Array<string>(5).fill("no-restricted-globals"),
    "test/sleeps": ["no-restricted-globals", "no-restricted-globals"],
    // Node's timer modules, whatever the name they are imported by, a testing folder's
    // sleep, and the sleeps no timer names: a signal that times out, a blocked thread.
    "test/timer-modules": Array<string>(4).fill("no-restricted-imports"),
    "testing/sleeps": ["no-restricted-globals"],
    "timer-modules": [],
    "signal-sleeps": [...Array<string>(3).fill("no-restricted-properties"), ...Array<string>(9).fill("no-restricted-syntax")],
    // Finding MI-10 of the seventh deep review of visual block 2 (#34): kept apart from the
    // sleeps, so that a false report here cannot hide behind a miss there in one count.
    "signal-waits": [],
    "sleeps.test": ["no-restricted-globals"],
    "sleeps.spec": ["no-restricted-globals"],
    timer: [],
    "e2e/audio-clock": ["no-restricted-globals"],
    "e2e/fetch": ["no-restricted-globals"],
    // A read of an audio clock, plain, optional and destructured; not a write, nor a class's
    // own field; the checked reader (audio-clock.ts) may read it.
    "bare-audio-clock": Array<string>(3).fill("no-restricted-syntax"),
    "audio-clock": [],
    // performance.now, Date.now, process.hrtime and process.uptime, then new Date() and
    // Date(), then the twelve reads through the global object (performance.now, Date.now,
    // new Date() and Date() through each of globalThis, window and self); not new Date(0),
    // directly or through the global object.
    clock: [...Array<string>(4).fill("no-restricted-properties"), ...Array<string>(14).fill("no-restricted-syntax")].sort(),
    // The clock readers (CLOCK_READERS) read a clock, directly or through the global object;
    // the bench page's timing module still may not use what the other restrictions refuse
    // (Promise.withResolvers, an enum, a global augmentation, a skipped test).
    "e2e/site/timing": ["no-restricted-properties", ...Array<string>(3).fill("no-restricted-syntax")],
    "src/cli/bin": [],
    // Each formatter given no locale, `undefined` or the empty list, called and constructed:
    // the five methods, localeCompare in each form, the formatters of Intl; then, in a
    // fixture of their own, so that one of them refused cannot pass for one of the refused
    // forms missed, none given a locale, nor a read of the locale (resolvedOptions).
    locale: Array<string>(24).fill("no-restricted-syntax"),
    "locale-named": [],
    // Vitest and Playwright: every focus or skip, at every level.
    "focused-test": ["no-restricted-syntax", "no-restricted-syntax"],
    "skipped-test": Array<string>(5).fill("no-restricted-syntax"),
    "skipped-browser-test": ["no-restricted-syntax", "no-restricted-syntax"],
    // A rejection's reason dropped by a callback that takes none; a leading parameter unused.
    "catch-without-reason": ["no-restricted-syntax"],
    "raw-html": [...Array<string>(3).fill("@typescript-eslint/no-deprecated"), ...Array<string>(15).fill("no-restricted-syntax")],
    "raw-html-jsx": Array<string>(8).fill("no-restricted-syntax"),
    // An error class alone, in each matcher of what a call throws, a rejection's included, by
    // its name or a namespace's; `every` asserted true, with a message and without, on an
    // optional chain, two joined (each), and by each matcher of true; none for
    // the error itself, a value's name or a constant's, the failing elements asserted empty,
    // or `every` compared otherwise.
    "class-only-throw": Array<string>(4).fill("no-restricted-syntax"),
    "every-true": Array<string>(10).fill("no-restricted-syntax"),
    // A part of an error's text, in each form, a matcher of a part or of some fields, anything,
    // a fallback, a nested choice, a matcher of expect as a side of one; none for a pattern of
    // RUNTIME_MESSAGES.
    "partial-throw": Array<string>(20).fill("no-restricted-syntax"),
    "exact-assertions": [],
    // A sleep on a page or a frame; an alternation in a matcher's regular expression, in
    // each matcher of text, and none where it is kept apart, escaped or a plain string.
    sleep: ["no-restricted-properties", "no-restricted-properties"],
    // (the two of what a call throws are parts of an error's text too).
    alternation: Array<string>(13).fill("no-restricted-syntax"),
    "alternation-free": [],
    "unused-leading-param": ["@typescript-eslint/no-unused-vars"],
    // In a module driver's code (MODULE_DRIVERS), a call by Reflect.apply outside the
    // boundary helper; inside it, or outside a driver's code, none.
    "ts/export-call": ["no-restricted-syntax"],
    "ts/exported": [],
    "reflect-apply": [],
    // A package's manifest named in a static and a dynamic import, a URL, a template and a path
    // joined, with a bundler's query or a fragment, npm's variables from it by a string, a
    // template and a name, and a bundler's define of the version; none for a name that only
    // resembles one, nor in the declaration of JSON modules.
    "manifest-reads": Array<string>(12).fill("no-restricted-syntax"),
    "manifest-free": [],
    // A root manifest.ts of another package than the one reader's (MANIFEST_READERS).
    manifest: ["no-restricted-syntax", "no-restricted-syntax"],
    "manifest-json.d": [],
    // A URL's pathname in an error's text, in a template, a sum and alone, in an error named
    // or reached through a namespace, with or without `new`; none for the path a user opens,
    // nor outside an error.
    "pathname-message": Array<string>(6).fill("no-restricted-syntax"),
  });
  const severities = results.flatMap((result) => result.messages.filter((message) => message.ruleId !== null).map((message) => message.severity));
  expect(new Set(severities)).toStrictEqual(new Set([ERROR]));
  const messages = results.flatMap((result) => result.messages.map((message) => message.message));
  expect(messages).toContain("Use a union of string literals or an `as const` object.");
  expect(messages).toContain("No global augmentation.");
  expect(messages).toContain(
    "Assert one text, not either of several (CLAUDE.md: tests prove presence): a matcher given a regular expression with an alternation passes on any branch; key what each case gives in a table and assert it exactly.",
  );
  expect(messages).toContain(`'waitForTimeout' is restricted from being used. ${SLEEP}`);
  expect(messages).toContain("Never focus or skip a test: run it, fix it, or discuss it (CLAUDE.md: never work around a test).");
  expect(messages).toContain("Name the locale (CLAUDE.md: never test only at the default): a formatter given none follows the machine's.");
  expect(messages).toContain("Assert the error itself, `new X(message)`, not its class alone: a class passes on any message, another refusal of it included (CLAUDE.md: an error is asserted whole).");
  expect(messages).toContain("Assert the elements that fail, `expect(xs.filter((x) => !ok(x))).toStrictEqual([])`, not `every` as true: its failure names none of them (CLAUDE.md: a kept state is compared by its values).");
  expect(messages).toContain(
    "Assert the error itself, `new X(message)`, a name holding it or `expect.objectContaining` with its message, not a part of it (CLAUDE.md: an error is asserted whole): a text another program decides, or whose words hold a number a build decides, is a pattern of RUNTIME_MESSAGES, with why; a number the pinned Node.js computes is asserted in all its digits.",
  );
  expect(messages).toContain("Name the reason a rejection carries: say where it goes (a log, a typed result, an error's cause), or drop it by a name starting with `_` and a comment saying why.");
  expect(messages).toContain(
    "'Promise.withResolvers' is restricted from being used. It is missing from browsers the friendly checks still explain (Safari before 17.4, Firefox before 121): use `new Promise`.",
  );
  expect(messages).toContain(`Unexpected use of 'fetch'. ${FETCH}`);
  expect(messages).toContain(
    "Read a package.json only through @poyetik/config/manifest, which hands out named fields and never the version: a version commit, which changes that field alone, then reaches no package of the light check (xtask's version_change).",
  );
  for (const timer of ["setTimeout", "setInterval"]) {
    expect(messages).toContain(`Unexpected use of '${timer}'. ${SLEEP}`);
  }
  expect(messages).toContain(`'performance.now' is restricted from being used. ${CLOCK}`);
  expect(messages).toContain(`'process.hrtime' is restricted from being used. ${CLOCK}`);
  expect(messages).toContain(`'process.uptime' is restricted from being used. ${CLOCK}`);
  expect(messages).toContain(CLOCK);
  expect(messages).toContain(
    "Call a module's export only through the driver's boundary helper (a function named `exported…`), which checks it and runs its call through the driver's failure handling: a call made otherwise escapes the guard the driver documents.",
  );
  expect(messages).toContain(
    "Read an audio context's clock through the package's checked reader (its audio-clock.ts): a browser may report one that is no time, which every AudioParam refuses.",
  );
  // The package's own ignores, then the outputs every package ignores.
  for (const ignored of ["ignored.ts", "coverage/x.ts", "reports/x.ts", ".stryker-tmp/x.ts", "playwright-report/x.ts", "test-results/x.ts"]) {
    expect(await eslint.isPathIgnored(path.join(POLICY, ignored)), ignored).toBe(true);
  }
  expect(await eslint.isPathIgnored(path.join(POLICY, "clean.ts"))).toBe(false);
});

test("refuses each member of the raw HTML family in its fixtures, one report each, and only there", async () => {
  const eslint = new ESLint({ cwd: POLICY, overrideConfigFile: true, overrideConfig: strict(POLICY, ["ignored.ts"]) });
  const results = await eslint.lintFiles(["raw-html.ts", "raw-html-jsx.tsx"]);
  // The text each report points at, from its column to its end column, on its line.
  const reported = results.flatMap((result) => {
    const lines = readFileSync(result.filePath, "utf8").split("\n");
    return result.messages
      .filter((message) => message.message.startsWith("Never parse a string as HTML into the page (RAW_HTML_SINKS)"))
      .map((message) => (lines[message.line - 1] ?? "").slice(message.column - 1, message.line === message.endLine ? (message.endColumn ?? 0) - 1 : undefined));
  });
  // Each form the fixtures write, reported once, as the code it points at: a member assigned or
  // called, an attribute set by name (either method, either case, a string or a template), a
  // key of an object, a JSX attribute in any case.
  expect(reported.toSorted()).toStrictEqual(
    [
      "element.innerHTML",
      "element.outerHTML",
      "frame.srcdoc",
      "element.insertAdjacentHTML",
      "element.setHTMLUnsafe",
      "document.createRange().createContextualFragment",
      'frame.setAttribute("srcdoc", text)',
      'frame.setAttributeNS(null, "SrcDoc", text)',
      'element.setAttribute("onclick", text)',
      "element.setAttributeNS(null, `onerror`, text)",
      "innerHTML: text",
      '"outerHTML": text',
      "srcdoc: text",
      "document.write",
      "globalThis.document.writeln",
      "dangerouslySetInnerHTML={{ __html: text }}",
      "srcDoc={text}",
      "srcdoc={text}",
      "SrcDoc={text}",
      "dangerouslySetInnerHTML: { __html: text }",
      '"srcDoc": text',
      "SrcDoc: text",
      '"srcdoc": text',
    ].toSorted(),
  );
  // Every member of the family is written by one of them at least, as a whole name (a handler's
  // as the start of one), so that "on" is not found inside another member's name.
  const written = ({ name, kind }: (typeof RAW_HTML_SINKS)[number]): RegExp => new RegExp(`(^|[^A-Za-z])${name}${kind === "handler attribute set" ? "[a-z]" : "([^A-Za-z]|$)"}`, "iu");
  expect(RAW_HTML_SINKS.filter((sink) => !reported.some((code) => written(sink).test(code)))).toStrictEqual([]);
  // A member written only inside another name is not found: the anchor holds.
  expect(written({ name: "on", kind: "handler attribute set" }).test("element.createContextualFragment")).toBe(false);
});

test("lets a test match part of an error's text only by a pattern reviewed once, with why", () => {
  const patterns = RUNTIME_MESSAGES.map(([pattern]) => pattern);
  expect(new Set(patterns).size).toBe(patterns.length);
  expect(RUNTIME_MESSAGES.filter(([, why]) => why === "")).toStrictEqual([]);
});

test("allows a timer in test code only to the reviewed timed waits, each named", () => {
  expect([TEST_FILES, TIMED_WAITS]).toStrictEqual([TESTS, ["**/e2e/audio-clock.ts"]]);
});

test("lets exactly test code and the reviewed configurations of its runners import test code", () => {
  const entries = strict(POLICY, [])
    .filter((config) => config.rules?.["poyetik/test-code-imports"] !== undefined)
    .map((config) => [config.files ?? "everywhere", config.rules?.["poyetik/test-code-imports"]]);
  expect(entries).toStrictEqual([
    ["everywhere", "error"],
    [[...TESTS, "**/playwright.config.ts", "**/astro.fixture.config.mjs", "**/astro.extra.config.mjs"], "off"],
  ]);
});

test("lets a runner's fixture build import test code, and refuses it in a sibling module", async () => {
  const eslint = new ESLint({ cwd: POLICY, overrideConfigFile: true, overrideConfig: strict(POLICY, []) });
  const results = await eslint.lintFiles(["astro.extra.config.mjs", "astro.other.config.mjs"]);
  expect(results.map((result) => [path.basename(result.filePath), result.messages.map((message) => message.ruleId ?? message.message)])).toStrictEqual([
    ["astro.extra.config.mjs", []],
    ["astro.other.config.mjs", ["poyetik/test-code-imports"]],
  ]);
});

test("refuses exactly fetch and the timers of a sleep by scope, each entry in its order, the last matching one deciding", () => {
  const fetch = { name: "fetch", message: FETCH };
  const timers = [
    { name: "setTimeout", message: SLEEP },
    { name: "setInterval", message: SLEEP },
  ];
  const rule = (globals: readonly object[]): unknown => ["error", { globals, checkGlobalObject: true }];
  const entries = strict(POLICY, [])
    .filter((config) => config.rules?.["no-restricted-globals"] !== undefined)
    .map((config) => [config.files ?? "everywhere", config.ignores ?? [], config.rules?.["no-restricted-globals"]]);
  expect(entries).toStrictEqual([
    ["everywhere", [], rule([fetch])],
    [TESTS, [], rule([fetch, ...timers])],
    [["**/fetch.ts"], [], rule([])],
    [TESTS.map((tests) => ["**/fetch.ts", tests]), [], rule(timers)],
    [["**/e2e/audio-clock.ts"], [], rule([fetch])],
  ]);
});

test("refuses exactly Node's timer modules in test code, but to the reviewed timed waits", () => {
  const entries = strict(POLICY, [])
    .filter((config) => config.rules?.["no-restricted-imports"] !== undefined)
    .map((config) => [config.files, config.ignores ?? [], config.rules?.["no-restricted-imports"]]);
  expect(entries).toStrictEqual([
    [
      TESTS,
      ["**/e2e/audio-clock.ts"],
      ["error", { paths: ["node:timers", "node:timers/promises", "timers", "timers/promises"].map((name) => ({ name, message: SLEEP })) }],
    ],
  ]);
});

test("a clock reader keeps exactly the general restrictions but the clock reads", () => {
  const readers = strict(POLICY, []).find((config) => config.files?.includes("**/e2e/site/timing.ts") === true);
  for (const rule of ["no-restricted-syntax", "no-restricted-properties"]) {
    const general = RULES[rule];
    const kept = readers?.rules?.[rule];
    expect(Array.isArray(general) && Array.isArray(kept)).toBe(true);
    const unclocked = Array.isArray(general) ? general.filter((entry: unknown) => !JSON.stringify(entry).includes(CLOCK)) : [];
    expect(kept).toStrictEqual(unclocked);
    expect(Array.isArray(general) ? general.length - unclocked.length : 0).toBeGreaterThan(0);
  }
});

test("an audio clock reader keeps exactly the general restrictions but the reads of an audio clock", () => {
  const audioClockMessage = "Read an audio context's clock through the package's checked reader (its audio-clock.ts)";
  expect(AUDIO_CLOCK_READERS).toStrictEqual(["**/audio-clock.ts"]);
  const readers = strict(POLICY, []).find((config) => config.files?.includes("**/audio-clock.ts") === true);
  for (const rule of ["no-restricted-syntax", "no-restricted-properties"]) {
    const general = RULES[rule];
    const kept = readers?.rules?.[rule];
    expect(Array.isArray(general) && Array.isArray(kept)).toBe(true);
    const unclocked = Array.isArray(general) ? general.filter((entry: unknown) => !JSON.stringify(entry).includes(audioClockMessage)) : [];
    expect(kept).toStrictEqual(unclocked);
  }
  const syntax = RULES["no-restricted-syntax"];
  expect(Array.isArray(syntax) ? syntax.filter((entry: unknown) => JSON.stringify(entry).includes(audioClockMessage)).length : 0).toBe(2);
});

test("the manifest reader keeps exactly the general restrictions but the names of a package's manifest", () => {
  const manifestMessage = "Read a package.json only through @poyetik/config/manifest";
  expect(MANIFEST_READERS).toStrictEqual(["manifest.ts"]);
  // Only the configuration of @poyetik/config itself exempts its reader: another package's
  // root manifest.ts is linted like any file (the policy fixture `manifest.ts`).
  expect(strict(POLICY, []).filter((config) => config.files?.includes("manifest.ts") === true)).toStrictEqual([]);
  const readers = strict(path.join(import.meta.dirname, ".."), []).find((config) => config.files?.includes("manifest.ts") === true);
  const general = RULES["no-restricted-syntax"];
  const kept = readers?.rules?.["no-restricted-syntax"];
  expect(Array.isArray(general) && Array.isArray(kept)).toBe(true);
  const unnamed = Array.isArray(general) ? general.filter((entry: unknown) => !JSON.stringify(entry).includes(manifestMessage)) : [];
  expect(kept).toStrictEqual(unnamed);
  expect(readers?.rules?.["no-restricted-properties"]).toStrictEqual(RULES["no-restricted-properties"]);
  expect(Array.isArray(general) ? general.filter((entry: unknown) => JSON.stringify(entry).includes(manifestMessage)).length : 0).toBe(5);
});

test("a module driver keeps every general restriction and adds only the calls of an export", () => {
  const exportMessage = "Call a module's export only through the driver's boundary helper";
  const drivers = strict(POLICY, []).find((config) => config.files?.includes(MODULE_DRIVERS[0] ?? "") === true);
  const syntax = RULES["no-restricted-syntax"];
  const drivenSyntax = drivers?.rules?.["no-restricted-syntax"];
  expect(Array.isArray(syntax) && Array.isArray(drivenSyntax)).toBe(true);
  const general = Array.isArray(syntax) ? syntax : [];
  const driven = Array.isArray(drivenSyntax) ? drivenSyntax : [];
  // The general rule: "error", then restrictions that each say why; none on the calls of an export.
  expect(general[0]).toBe("error");
  for (const entry of general.slice(1)) {
    expect(typeof entry === "object" && entry !== null && "message" in entry, JSON.stringify(entry)).toBe(true);
    expect(JSON.stringify(entry)).not.toContain(exportMessage);
  }
  // A driver's: exactly the general one (the clock reads included), then the calls of an export.
  expect(driven.slice(0, general.length)).toStrictEqual(general);
  const added = driven.slice(general.length);
  expect(added.length).toBeGreaterThan(0);
  for (const entry of added) {
    expect(JSON.stringify(entry)).toContain(exportMessage);
  }
  expect(drivers?.rules?.["no-restricted-properties"]).toStrictEqual(RULES["no-restricted-properties"]);
});

test("each JSDoc context of the policy is triggered by a fixture", async () => {
  expect(JSDOC_CONTEXTS.length).toBeGreaterThan(0);
  for (const context of JSDOC_CONTEXTS) {
    // That context alone, without the functions, classes and methods required besides.
    const alone: Linter.Config = {
      files: ["**/*.ts"],
      languageOptions: { parser: tseslint.parser },
      plugins: { jsdoc },
      rules: {
        "jsdoc/require-jsdoc": [
          "error",
          {
            publicOnly: false,
            require: { FunctionDeclaration: false, ClassDeclaration: false, MethodDefinition: false },
            checkConstructors: false,
            checkGetters: false,
            checkSetters: false,
            contexts: [context],
          },
        ],
      },
    };
    const eslint = new ESLint({ cwd: POLICY, overrideConfigFile: true, overrideConfig: alone });
    const results = await eslint.lintFiles(["*.ts"]);
    const triggered = results.flatMap((result) => result.messages.filter((message) => message.ruleId === "jsdoc/require-jsdoc"));
    expect(triggered.length, context).toBeGreaterThan(0);
  }
});

test("extra configuration comes last and applies", async () => {
  const eslint = new ESLint({
    cwd: POLICY,
    overrideConfigFile: true,
    overrideConfig: strict(POLICY, [], { files: ["var.ts"], rules: { "no-var": "off" } }),
  });
  const [result] = await eslint.lintFiles(["var.ts"]);
  expect(result?.messages).toStrictEqual([]);
});

test("the base tsconfig rejects what each strict setting forbids", () => {
  const parsed = ts.getParsedCommandLineOfConfigFile(path.join(COMPILER, "tsconfig.json"), {}, {
    ...ts.sys,
    onUnRecoverableConfigFileDiagnostic: () => undefined,
  });
  const files = readdirSync(COMPILER).filter((name) => name.endsWith(".ts"));
  const program = ts.createProgram(
    files.map((name) => path.join(COMPILER, name)),
    parsed?.options ?? {},
  );
  const reported = Object.fromEntries(
    files.map((name) => [
      path.basename(name, ".ts"),
      ts
        .getPreEmitDiagnostics(program, program.getSourceFile(path.join(COMPILER, name)))
        .map((diagnostic) => diagnostic.code),
    ]),
  );
  expect(reported).toStrictEqual({
    erasable: [1294], // erasableSyntaxOnly: no enum
    "exact-optional": [2375], // exactOptionalPropertyTypes
    "implicit-any": [7006], // strict: noImplicitAny
    "implicit-return": [2366], // noImplicitReturns
    "index-signature": [4111], // noPropertyAccessFromIndexSignature
    "unchecked-index": [2322], // noUncheckedIndexedAccess
    "unknown-catch": [18046], // useUnknownInCatchVariables
    "unused-local": [6133], // noUnusedLocals
  });
});
