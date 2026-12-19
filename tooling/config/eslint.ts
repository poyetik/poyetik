// The strict linting policy shared by every TypeScript package (see CLAUDE.md): no escape
// hatch can weaken the type system. Each package's eslint.config.js calls `strict`.
import path from "node:path";
import js from "@eslint/js";
import type { Linter } from "eslint";
import { defineConfig, type Config } from "eslint/config";
import jsdoc from "eslint-plugin-jsdoc";
import tseslint from "typescript-eslint";
import { INFERRED_RULE, inferredRule } from "./inferred.ts";
import { TEST_CODE_RULE, testCodeRule } from "./imports.ts";

/**
 * What `jsdoc/require-jsdoc` requires a comment on, besides functions, classes and their
 * methods: every other named item, exported or not, as Rust's `missing_docs` and
 * `missing_docs_in_private_items` do. A policy fixture triggers each one
 * (`test/policy.test.ts` fails on a context no fixture triggers).
 */
export const JSDOC_CONTEXTS: readonly string[] = [
  "TSInterfaceDeclaration",
  "TSTypeAliasDeclaration",
  "PropertyDefinition",
  // The members of an interface, as the members of a class (named object types are
  // interfaces: consistent-type-definitions). Not those of an inline object type, such as
  // a parameter's, which are no more items than inline callbacks are.
  "TSInterfaceBody > TSPropertySignature",
  "TSInterfaceBody > TSMethodSignature",
  // Constants at the top level of a module, or of a module declaration (`declare module`).
  ":matches(Program, TSModuleBlock) > VariableDeclaration",
  "ExportNamedDeclaration[declaration.type='VariableDeclaration']",
];

/** Why `fetch` is refused outside {@link FETCH_HELPERS}. */
const FETCH_MESSAGE = "Fetch through the package's checked helper (its fetch.ts), which refuses a response that is not 2xx and names the URL.";

/**
 * Why reading a clock is refused outside {@link CLOCK_READERS}: tests are deterministic, and
 * the engine counts time in samples.
 */
const CLOCK_MESSAGE = "Read no clock (CLAUDE.md: tests are deterministic): only the files of CLOCK_READERS read one.";

/**
 * Why formatting without a locale is refused: it follows the machine's locale, which a test
 * run does not vary (CLAUDE.md: never test only at the default), so a text that must not
 * change with it would pass every test and change for a user.
 */
const LOCALE_MESSAGE = "Name the locale (CLAUDE.md: never test only at the default): a formatter given none follows the machine's.";

/**
 * The selector of a call given no locale at argument `index`: none, `undefined` or the empty
 * list (`[]`, which falls back to the machine's locale as no locale does), one source for
 * every formatter of {@link LOCALE_SYNTAX}.
 */
function noLocale(index: number): string {
  return `:matches([arguments.length<${String(index + 1)}], [arguments.${String(index)}.type='Identifier'][arguments.${String(index)}.name='undefined'], [arguments.${String(index)}.type='ArrayExpression'][arguments.${String(index)}.elements.length=0])`;
}

/**
 * The formatters that follow the machine's locale when given none, `undefined` or the empty
 * list: the `toLocale…` methods and `localeCompare` of strings, numbers and dates, and the
 * formatters of `Intl`, called or constructed. Not a read of the locale itself
 * (`resolvedOptions()`), which a test emulating a locale asserts first. A locale given
 * through a variable that holds `undefined` is beyond a syntax rule, and so is one read from
 * the environment and passed on (`navigator.language`): a choice of the user's locale the
 * reader sees, whose text is meant to vary with it.
 */
const LOCALE_SYNTAX: readonly { readonly selector: string; readonly message: string }[] = [
  { selector: `CallExpression[callee.property.name=/^toLocale(String|DateString|TimeString|UpperCase|LowerCase)$/]${noLocale(0)}`, message: LOCALE_MESSAGE },
  { selector: `CallExpression[callee.property.name='localeCompare']${noLocale(1)}`, message: LOCALE_MESSAGE },
  {
    selector: `:matches(CallExpression, NewExpression)[callee.object.name='Intl'][callee.property.name=/^(NumberFormat|DateTimeFormat|Collator|PluralRules|RelativeTimeFormat|ListFormat|Segmenter|DisplayNames|DurationFormat)$/]${noLocale(0)}:not(MemberExpression[property.name='resolvedOptions'] > *)`,
    message: LOCALE_MESSAGE,
  },
];

/**
 * The matchers of text, Vitest's and Playwright's, whose argument may be a regular
 * expression: an alternation in it is refused ({@link ALTERNATION_MESSAGE}).
 */
const TEXT_MATCHERS: readonly string[] = ["toMatch", "toHaveText", "toContainText", "toHaveAccessibleName", "toHaveAccessibleDescription", "toHaveValue", "toHaveTitle", "toHaveURL", "toHaveAttribute", "toThrow", "toThrowError"];

/** Why a regular expression with an alternation is refused as a matcher's text. */
const ALTERNATION_MESSAGE = "Assert one text, not either of several (CLAUDE.md: tests prove presence): a matcher given a regular expression with an alternation passes on any branch; key what each case gives in a table and assert it exactly.";

/** Why a sleep is refused. */
const SLEEP_MESSAGE = "Wait for what the test needs (a poll, an event, the next recorded repaint), never for a time (CLAUDE.md: tests are deterministic).";

/** The names of classes, as an attribute of a selector: capitalized, with a lower-case letter. */
const CLASS_NAME = "/^[A-Z][A-Za-z0-9]*[a-z]/";

/** Why a part of an error's text is refused as what a call throws. */
const PARTIAL_MESSAGE =
  "Assert the error itself, `new X(message)`, a name holding it or `expect.objectContaining` with its message, not a part of it (CLAUDE.md: an error is asserted whole): a text another program decides, or whose words hold a number a build decides, is a pattern of RUNTIME_MESSAGES, with why; a number the pinned Node.js computes is asserted in all its digits.";

/**
 * The patterns of errors whose whole text another program decides, or whose words hold a
 * number a build decides, each with why: the only parts of an error's text a test may match.
 * A number the tests' own runtime computes, the pinned Node.js (`.node-version`), is the same
 * at every run: it is asserted in all its digits, never matched.
 */
export const RUNTIME_MESSAGES: readonly (readonly [string, string])[] = [
  ["ENOENT", "Node's words of a file that is missing, with its path"],
  ["Command failed", "Node's words of a command that fails, with the command whole"],
  ["^not JSON: SyntaxError", "V8's words of a text that is no JSON, after the prefix"],
  ["^not JSON \\(", "V8's words of a text that is no JSON, after the prefix"],
  ["^mixing 2 cables into one inlet at 48 kHz in binary64: the patch without it costs \\d+ instructions more than the patch holding it$", "a count of instructions the engine's build decides"],
];

/** The matchers of what a call throws that the lint holds to an exact error, in one list (the gates read it too). */
export const THROW_MATCHERS: readonly string[] = ["toThrow", "toThrowError"];

/** {@link THROW_MATCHERS}, as a selector's regular expression of a name. */
const THROWING = `/^(${THROW_MATCHERS.join("|")})$/`;

/** The regular expressions of {@link RUNTIME_MESSAGES}, as a selector. */
const REVIEWED = `Literal:matches(${RUNTIME_MESSAGES.map(([pattern]) => `[regex.pattern=${JSON.stringify(pattern)}]`).join(", ")})`;

/**
 * What `toThrow` may be given, a closed list: an error built, or a name or a property of a
 * value (a class alone is the rule above's), never a member of `expect`; a call that is no
 * matcher of `expect`; a choice between two errors built or named; `expect.objectContaining`
 * with a `message` that is no matcher; a pattern of {@link RUNTIME_MESSAGES}. Never a pattern
 * or a text built by `RegExp` or `String`, called or constructed; a text a call of the test's
 * own returns is beyond a syntax rule.
 */
const THROWN = [
  "NewExpression:not([callee.name=/^(RegExp|String)$/]), Identifier, MemberExpression:not([object.name='expect'])",
  "CallExpression:not([callee.object.name='expect']):not([callee.name=/^(RegExp|String)$/])",
  "ConditionalExpression[consequent.type=/^(NewExpression|Identifier|MemberExpression)$/][alternate.type=/^(NewExpression|Identifier|MemberExpression)$/]:not([consequent.object.name='expect'], [alternate.object.name='expect'], [consequent.callee.name=/^(RegExp|String)$/], [alternate.callee.name=/^(RegExp|String)$/])",
  "CallExpression[callee.object.name='expect'][callee.property.name='objectContaining']:has(Property[key.name='message']:not([value.type='CallExpression'][value.callee.object.name='expect']))",
  REVIEWED,
].join(", ");

/**
 * The members of the platform that parse a string as HTML into a live document, or run it as
 * script through markup, one family (`CLAUDE.md`: neutralize and ban by family): a property
 * (`innerHTML`, `outerHTML`, an iframe's `srcdoc`) assigned or given as a key of an object (an
 * `Object.assign`), a method called (`insertAdjacentHTML`, `setHTMLUnsafe`, a range's
 * `createContextualFragment`), a method of the document (`write`, `writeln`), React's
 * attributes (`dangerouslySetInnerHTML`, `srcDoc`) in JSX in any case or as a key of the
 * factory's object, and an attribute set by name with `setAttribute` or `setAttributeNS`, in
 * any case, as a string or a template's opening text: an iframe's `srcdoc`, and every event
 * handler (`on…`), whose value runs as script. Patch text and every other text from data
 * reaches a page as text (`textContent`, a JSX child) or as elements built one by one, never
 * through them. The document's `execCommand` (`insertHTML`) is refused by
 * `@typescript-eslint/no-deprecated`, the DOM's types marking it deprecated, not by this
 * family. Parsing into an inert document (`DOMParser`, `Document.parseHTMLUnsafe`), which runs
 * no script and shows nothing, is not one of them; moving what it parsed into the page
 * afterwards (`replaceChildren(...parsed.body.childNodes)`) runs what that holds, and is left to
 * review, since no syntax tells parsed content from elements built one by one. A member reached through an
 * alias, a `Reflect` call or a name computed at run time is beyond a syntax rule, as a clock
 * reached through one is, and `.astro` files are outside every rule of the policy (ESLint reads
 * none until eslint-plugin-astro, #15 step 1).
 */
export const RAW_HTML_SINKS: readonly {
  readonly name: string;
  readonly kind: "property" | "method" | "document method" | "attribute" | "attribute set" | "handler attribute set";
}[] = [
  { name: "innerHTML", kind: "property" },
  { name: "outerHTML", kind: "property" },
  { name: "srcdoc", kind: "property" },
  { name: "insertAdjacentHTML", kind: "method" },
  { name: "setHTMLUnsafe", kind: "method" },
  { name: "createContextualFragment", kind: "method" },
  { name: "write", kind: "document method" },
  { name: "writeln", kind: "document method" },
  { name: "dangerouslySetInnerHTML", kind: "attribute" },
  { name: "srcDoc", kind: "attribute" },
  { name: "srcdoc", kind: "attribute set" },
  { name: "on", kind: "handler attribute set" },
];

/**
 * A member named `name`, as a selector's attributes: written `.name`, the one form
 * `@typescript-eslint/dot-notation` leaves a literal name.
 */
function named(name: string): string {
  return `[computed=false][property.name='${name}']`;
}

/**
 * A key `name` of an object written in place, as a name or a string: what `Object.assign` or a
 * factory reads; `name` a selector's value, a quoted name or a regular expression.
 */
function keyed(name: string): string {
  return `ObjectExpression > Property[computed=false]:matches([key.name=${name}], [key.value=${name}])`;
}

/**
 * A call of `setAttribute` or `setAttributeNS` whose attribute name (their first and second
 * argument) matches `pattern`, a selector's regular expression, written as a string or as a
 * template's opening text.
 */
function attributeSet(pattern: string): string {
  return [
    { method: "setAttribute", index: "0" },
    { method: "setAttributeNS", index: "1" },
  ]
    .map(({ method, index }) => `CallExpression[callee.computed=false][callee.property.name='${method}']:matches([arguments.${index}.value=${pattern}], [arguments.${index}.quasis.0.value.cooked=${pattern}])`)
    .join(", ");
}

/** The selector of each member of {@link RAW_HTML_SINKS}, used as its kind uses it. */
const RAW_HTML_SELECTORS = RAW_HTML_SINKS.map(({ name, kind }) => {
  switch (kind) {
    case "property":
      return `AssignmentExpression > MemberExpression.left${named(name)}, ${keyed(`'${name}'`)}`;
    case "method":
      return `CallExpression > MemberExpression.callee${named(name)}`;
    case "document method":
      return `CallExpression > MemberExpression.callee${named(name)}:matches([object.name='document'], [object.property.name='document'])`;
    case "attribute":
      // In any case, as React passes the attribute on to the element, whose attributes ignore it.
      return `JSXAttribute[name.name=/^${name}$/i], ${keyed(`/^${name}$/i`)}`;
    case "attribute set":
      return attributeSet(`/^${name}$/i`);
    case "handler attribute set":
      return attributeSet(`/^${name}/i`);
  }
});

/** The restricted syntax that is not a clock read: what a clock reader keeps refusing. */
const SYNTAX: readonly { readonly selector: string; readonly message: string }[] = [
  { selector: "TSEnumDeclaration", message: "Use a union of string literals or an `as const` object." },
  { selector: "TSNamespaceExportDeclaration, TSModuleDeclaration[global=true]", message: "No global augmentation." },
  // A focused or skipped test drops the others or itself silently (Vitest and
  // Playwright: `test.only`, `describe.skip`, `test.describe.fixme`, `it.todo`…).
  {
    selector:
      "MemberExpression[property.name=/^(only|skip|todo|fixme|skipIf|runIf)$/]:matches([object.name=/^(describe|it|test|suite)$/], [object.object.name=/^(describe|it|test|suite)$/])",
    message: "Never focus or skip a test: run it, fix it, or discuss it (CLAUDE.md: never work around a test).",
  },
  ...LOCALE_SYNTAX,
  // HTML parsed from a string into the page runs what the string holds: patch text shown by
  // the editor, a name from a file, any text from data, is set as text or built as elements.
  {
    selector: RAW_HTML_SELECTORS.join(", "),
    message: "Never parse a string as HTML into the page (RAW_HTML_SINKS): set text as text (`textContent`, a JSX child) or build the elements, so that no text from data can run as markup.",
  },
  // A test proves presence: a regular expression with an alternation passed to a matcher of
  // text accepts either branch, so that it proves neither (a table of what each case gives,
  // asserted exactly, says which). An escaped bar (`\|`) is a character, not an alternation.
  {
    selector: `CallExpression[callee.property.name=/^(${TEXT_MATCHERS.join("|")})$/] > Literal.arguments[regex.pattern=/(^|[^\\\\])\\|/]`,
    message: ALTERNATION_MESSAGE,
  },
  // A test proves the exact value it knows: an error class alone passes on any message,
  // another refusal of the same class included (the error itself, `new X(message)`, compares
  // its name and its message), and `every(...)` asserted true says nothing of which element
  // failed (the elements failing, asserted empty, name them).
  {
    // A class's name is capitalized with a lower-case letter; a constant's, in capitals
    // alone, may hold the error itself.
    selector: `CallExpression[callee.property.name=${THROWING}] > :matches(Identifier.arguments[name=${CLASS_NAME}], MemberExpression.arguments[property.name=${CLASS_NAME}])`,
    message: "Assert the error itself, `new X(message)`, not its class alone: a class passes on any message, another refusal of it included (CLAUDE.md: an error is asserted whole).",
  },
  // An error's text given in part (a substring, a pattern, a matcher of some fields, a
  // fallback) passes on any error holding that part: what `toThrow` may be given is a closed
  // list, THROWN. Beyond a syntax rule, left to review: a name holding a string or a pattern,
  // or a call returning one (a helper of the test's own), a `message` nested in another field
  // of `objectContaining`, an error's text asserted by another matcher (`toMatch`, `toMatchObject`).
  {
    selector: `CallExpression[callee.property.name=${THROWING}] > *.arguments:not(${THROWN})`,
    message: PARTIAL_MESSAGE,
  },
  {
    // Anywhere in what `expect`, `expect.soft` or `expect.poll` is given (an `every` joined to
    // another, on an optional chain, or in the function polled), by any matcher of true.
    selector:
      "CallExpression:matches([callee.property.name=/^(toBe|toEqual|toStrictEqual)$/][arguments.0.value=true], [callee.property.name='toBeTruthy']) > MemberExpression.callee > CallExpression.object:matches([callee.name='expect'], [callee.object.name='expect'][callee.property.name=/^(soft|poll)$/]) CallExpression[callee.property.name='every']",
    message: "Assert the elements that fail, `expect(xs.filter((x) => !ok(x))).toStrictEqual([])`, not `every` as true: its failure names none of them (CLAUDE.md: a kept state is compared by its values).",
  },
  // The sleeps of PROPERTIES through the global object, which `no-restricted-properties`
  // cannot see (it matches a bare object name only), here so that a clock reader keeps them; a
  // sleep reached through an alias is beyond a syntax rule, as a clock is.
  {
    selector: ["[property.name='timeout'][object.property.name='AbortSignal']", "[property.name=/^(wait|waitAsync)$/][object.property.name='Atomics']"].map((sleep) => `MemberExpression${sleep}[object.object.name=/^(globalThis|window|self)$/]`).join(", "),
    message: SLEEP_MESSAGE,
  },
  // A file named in an error by its URL's `pathname`, which a URL encodes (a space as `%20`,
  // an accent as its bytes, a drive as `/C:/`), not by the path a user opens: anywhere in what
  // an error class (a name ending in `Error`, bare or through a namespace) is constructed with,
  // by `new` or called without it, which constructs a built-in error the same way. A message
  // written elsewhere (a stream, a log) is beyond the rule, left to review.
  {
    selector: ":matches(NewExpression, CallExpression):matches([callee.name=/Error$/], [callee.property.name=/Error$/]) MemberExpression[property.name='pathname']",
    message: "Name a file by the path a user opens, `fileURLToPath(url)`, never by a URL's `pathname`, which a URL encodes (CLAUDE.md: a message names a file by the path a user opens).",
  },
  // A rejection's reason, dropped by a callback that takes none, is lost without a word.
  {
    selector: "CallExpression[callee.property.name='catch'][arguments.0.type=/^(ArrowFunctionExpression|FunctionExpression)$/][arguments.0.params.length=0]",
    message: "Name the reason a rejection carries: say where it goes (a log, a typed result, an error's cause), or drop it by a name starting with `_` and a comment saying why.",
  },
];

/**
 * The clock reads written as syntax: the current date and time read without a timestamp
 * (`new Date()`, `Date()`), directly or through the global object (`globalThis`, `window`,
 * `self`), and `performance.now` and `Date.now` through the global object, which
 * `no-restricted-properties` cannot see (it matches only a bare object name). A clock
 * reached through an alias is beyond a syntax rule.
 */
const CLOCK_SYNTAX: readonly { readonly selector: string; readonly message: string }[] = [
  { selector: "NewExpression[callee.name='Date'][arguments.length=0], CallExpression[callee.name='Date']", message: CLOCK_MESSAGE },
  { selector: ":matches(NewExpression[arguments.length=0], CallExpression)[callee.property.name='Date'][callee.object.name=/^(globalThis|window|self)$/]", message: CLOCK_MESSAGE },
  { selector: "MemberExpression[property.name='now'][object.property.name=/^(performance|Date)$/][object.object.name=/^(globalThis|window|self)$/]", message: CLOCK_MESSAGE },
];

/** Why reading an audio context's clock is refused outside {@link AUDIO_CLOCK_READERS}. */
const AUDIO_CLOCK_MESSAGE =
  "Read an audio context's clock through the package's checked reader (its audio-clock.ts): a browser may report one that is no time, which every AudioParam refuses.";

/**
 * The reads of an audio context's clock (`currentTime`): a property read, plain or optional,
 * and a destructuring (a read by its name as a string is `dot-notation`'s). Not a write (a
 * test's fake sets its clock), nor a class's read of its own field (`this.currentTime`, a fake's).
 */
const AUDIO_CLOCK_SYNTAX: readonly { readonly selector: string; readonly message: string }[] = [
  {
    selector: "MemberExpression[property.name='currentTime'][object.type!='ThisExpression']:not(AssignmentExpression > MemberExpression.left)",
    message: AUDIO_CLOCK_MESSAGE,
  },
  { selector: "ObjectPattern > Property[key.name='currentTime']", message: AUDIO_CLOCK_MESSAGE },
];

/** Why naming a package's manifest, or a variable npm sets from it, is refused outside {@link MANIFEST_READERS}. */
const MANIFEST_MESSAGE =
  "Read a package.json only through @poyetik/config/manifest, which hands out named fields and never the version: a version commit, which changes that field alone, then reaches no package of the light check (xtask's version_change).";

/**
 * The names of a package's manifest and of the variables npm sets from it, by which code
 * reads them: a string or a part of a template that is `package.json` or ends with
 * `/package.json` (a file read, an import, a URL, a path joined), and every
 * `npm_package_` variable (`npm_package_version` above all), as a name or a string, and so in
 * a `define` of a bundler too; the name may carry a bundler's query or a fragment
 * (`package.json?raw`, `package.json#x`). A path to the file computed otherwise, a dependency
 * reading its consumer's manifest at run time, and an `.astro` file's code, which ESLint does
 * not read until eslint-plugin-astro (#15 step 1), are beyond this rule.
 */
const MANIFEST_SYNTAX: readonly { readonly selector: string; readonly message: string }[] = [
  { selector: "Literal[value=/(^|\\u002f)package\\.json([?#].*)?$/]", message: MANIFEST_MESSAGE },
  { selector: "TemplateElement[value.cooked=/(^|\\u002f)package\\.json([?#].*)?$/]", message: MANIFEST_MESSAGE },
  { selector: "Identifier[name=/^npm_package_/]", message: MANIFEST_MESSAGE },
  { selector: "Literal[value=/^npm_package_/]", message: MANIFEST_MESSAGE },
  { selector: "TemplateElement[value.cooked=/^npm_package_/]", message: MANIFEST_MESSAGE },
];

/**
 * Why calling a function by `Reflect.apply` is refused in a module driver's code
 * ({@link MODULE_DRIVERS}) outside its boundary helper.
 */
const EXPORT_CALL_MESSAGE =
  "Call a module's export only through the driver's boundary helper (a function named `exported…`), which checks it and runs its call through the driver's failure handling: a call made otherwise escapes the guard the driver documents.";

/**
 * A call by `Reflect.apply` (how a driver calls a module's export it read as unknown)
 * anywhere but inside a function declaration named `exported…`: the one place each driver
 * checks an export and hands out its call, guarded.
 */
const EXPORT_CALL_SYNTAX: readonly { readonly selector: string; readonly message: string }[] = [
  {
    selector: "CallExpression[callee.object.name='Reflect'][callee.property.name='apply']:not(FunctionDeclaration[id.name=/^exported/] *)",
    message: EXPORT_CALL_MESSAGE,
  },
];

/** The restricted properties that are not a clock read: what a clock reader keeps refusing. */
const PROPERTIES: readonly { readonly object?: string; readonly property: string; readonly message: string }[] = [
  // Playwright's sleep, on a page or a frame: whatever object holds it.
  { property: "waitForTimeout", message: SLEEP_MESSAGE },
  // Sleeps no timer names: a signal that times out, a wait on shared memory (blocking or not).
  { object: "AbortSignal", property: "timeout", message: SLEEP_MESSAGE },
  { object: "Atomics", property: "wait", message: SLEEP_MESSAGE },
  { object: "Atomics", property: "waitAsync", message: SLEEP_MESSAGE },
  {
    object: "Promise",
    property: "withResolvers",
    message: "It is missing from browsers the friendly checks still explain (Safari before 17.4, Firefox before 121): use `new Promise`.",
  },
];

/** The clock reads written as properties of a global named directly. */
const CLOCK_PROPERTIES: readonly { readonly object: string; readonly property: string; readonly message: string }[] = [
  { object: "performance", property: "now", message: CLOCK_MESSAGE },
  { object: "Date", property: "now", message: CLOCK_MESSAGE },
  { object: "process", property: "hrtime", message: CLOCK_MESSAGE },
  { object: "process", property: "uptime", message: CLOCK_MESSAGE },
];

/**
 * What the restriction rules change of a file ({@link restrictions}): a clock reader reads a
 * clock, an audio clock reader an audio clock, a manifest reader a package's manifest, and a
 * module driver calls a module's export only through its boundary helper.
 */
type Restricted = "clock reader" | "audio clock reader" | "module driver" | "manifest reader";

/**
 * The two restriction rules of a file that is `restricted`: the one source of the general rules,
 * of the exemptions of {@link CLOCK_READERS}, {@link AUDIO_CLOCK_READERS} and
 * {@link MANIFEST_READERS}, which can therefore
 * drop only their own reads, and of the drivers' rule ({@link MODULE_DRIVERS}), which adds
 * only its own, every other restriction staying.
 */
function restrictions(...restricted: readonly Restricted[]): Linter.RulesRecord {
  return {
    "no-restricted-syntax": ["error", ...SYNTAX, ...(restricted.includes("clock reader") ? [] : CLOCK_SYNTAX), ...(restricted.includes("audio clock reader") ? [] : AUDIO_CLOCK_SYNTAX), ...(restricted.includes("manifest reader") ? [] : MANIFEST_SYNTAX), ...(restricted.includes("module driver") ? EXPORT_CALL_SYNTAX : [])],
    "no-restricted-properties": ["error", ...PROPERTIES, ...(restricted.includes("clock reader") ? [] : CLOCK_PROPERTIES)],
  };
}

/**
 * The timers a sleep is made of (`await new Promise((resolve) => { setTimeout(resolve, ms); })`),
 * refused in test code ({@link TEST_FILES}) but in {@link TIMED_WAITS}: a test waits for what
 * it needs, never for a time. The code under test may run a timer (a poll with a bound).
 */
const SLEEP_GLOBALS: readonly { readonly name: string; readonly message: string }[] = ["setTimeout", "setInterval"].map((name) => ({ name, message: SLEEP_MESSAGE }));

/**
 * The modules of Node's timers, by each of their names, whose import binds a timer no rule of
 * globals sees, refused in test code ({@link TEST_FILES}) but in {@link TIMED_WAITS}. A
 * module imported by a computed or dynamic import is beyond this rule.
 */
const SLEEP_IMPORTS: readonly { readonly name: string; readonly message: string }[] = ["node:timers", "node:timers/promises", "timers", "timers/promises"].map((name) => ({ name, message: SLEEP_MESSAGE }));

/**
 * What a file may call of the globals {@link globals} refuses: `fetch` (a fetch helper,
 * {@link FETCH_HELPERS}), the timers of a sleep (code that is no test, or a timed wait,
 * {@link TIMED_WAITS}).
 */
type Allowed = "fetch" | "timers";

/**
 * The rule refusing globals, bare or through the global object (`globalThis`, `window`,
 * `self`, declared as globals by {@link strict} so that the rule sees them): `fetch` and the
 * timers of a sleep, but those `allowed`. The one source of every entry, so that an
 * exemption drops only its own globals.
 */
function globals(...allowed: readonly Allowed[]): Linter.RuleEntry {
  const refused = [...(allowed.includes("fetch") ? [] : [{ name: "fetch", message: FETCH_MESSAGE }]), ...(allowed.includes("timers") ? [] : SLEEP_GLOBALS)];
  return ["error", { globals: refused, checkGlobalObject: true }];
}

/**
 * The rules the policy sets itself, on top of the recommended and strict configurations
 * it starts from. Every rule set here, unless it is turned off, is proven by a policy
 * fixture that breaks it (`test/policy.test.ts` fails on a rule no fixture breaks).
 */
export const RULES: Linter.RulesRecord = {
  // No type assertions (`x as T`, `<T>x`): prove types with type guards instead. `as const` stays allowed.
  "@typescript-eslint/consistent-type-assertions": ["error", { assertionStyle: "never" }],
  "@typescript-eslint/no-unsafe-type-assertion": "error",
  "@typescript-eslint/no-non-null-assertion": "error",
  // Rest arguments included (`...args: any[]`), and never fixed silently to `unknown`: the defaults.
  "@typescript-eslint/no-explicit-any": "error",
  "@typescript-eslint/ban-ts-comment": ["error", { "ts-expect-error": true, "ts-ignore": true, "ts-nocheck": true }],
  // Conditions must be real booleans: no truthiness on strings, numbers or nullable values.
  "@typescript-eslint/strict-boolean-expressions": ["error", { allowString: false, allowNumber: false, allowNullableObject: false }],
  "@typescript-eslint/switch-exhaustiveness-check": ["error", { considerDefaultExhaustiveForUnions: false, requireDefaultForNonUnion: true }],
  "@typescript-eslint/explicit-module-boundary-types": "error",
  "@typescript-eslint/prefer-readonly": "error",
  "@typescript-eslint/consistent-type-imports": "error",
  "@typescript-eslint/no-import-type-side-effects": "error",
  // Restricted syntax and properties: what is refused everywhere (an enum, a global
  // augmentation, a focused or skipped test, a formatter given no locale, an alternation in
  // a matcher's text, Playwright's sleep, and, in
  // code that runs in browsers, APIs newer than what the friendly capability checks
  // explain: the playground names a missing AudioWorklet, not a TypeError; they are banned
  // here one by one until a baseline is declared), the clock reads, and the reads of an
  // audio context's clock.
  ...restrictions(),
  // Every named item is documented, exported or not, as in Rust (missing_docs and
  // missing_docs_in_private_items): functions, classes, interfaces and their members,
  // types, and module-level constants. Inline callbacks are not items and need none.
  "jsdoc/require-jsdoc": [
    "error",
    {
      publicOnly: false,
      require: { FunctionDeclaration: true, ClassDeclaration: true, MethodDefinition: true },
      checkConstructors: false,
      checkGetters: true,
      checkSetters: true,
      contexts: JSDOC_CONTEXTS,
    },
  ],
  "jsdoc/require-description": "error",
  "jsdoc/require-param": "off", // parameters are typed; describe them in the description when useful
  "jsdoc/require-returns": "off", // return types are typed
  eqeqeq: "error",
  // Names say what they hold (`error`, not `e`), as Clippy's min_ident_chars in Rust:
  // only the conventional loop and coordinate names are shorter.
  "id-length": ["error", { min: 2, exceptions: ["i", "j", "x", "y"], properties: "never" }],
  // A name means one thing in a scope: an inner declaration never hides an outer one.
  "no-shadow": "off",
  "@typescript-eslint/no-shadow": ["error", { hoist: "all", builtinGlobals: true }], // even a name declared further down
  // Parameters are never reassigned nor mutated, except the mutable-by-design objects
  // received to be drawn on or written into: canvas contexts and DOM elements.
  "no-param-reassign": ["error", { props: true, ignorePropertyModificationsFor: ["canvas", "element"] }],
  // A response is read only once its status is checked: `fetch` resolves on a 404 too,
  // whose empty body would then be parsed as JSON or compiled as WebAssembly, an error
  // naming neither the URL nor the status. Each package fetches through one checked helper,
  // in its file named `fetch.ts` (FETCH_HELPERS), tested to throw on a status that is not 2xx.
  // Bare or through the global object; in test code, the timers of a sleep too (TEST_FILES).
  "no-restricted-globals": globals("timers"),
  "prefer-const": "error",
  "no-var": "error",
  // Every unused parameter is reported, a leading one too (`args: "all"`), unless its name
  // says it is dropped on purpose (`_`, with a comment saying why): a rejection's reason
  // above all, which a `.catch` callback must name (the restricted syntax above).
  "@typescript-eslint/no-unused-vars": ["error", { args: "all", argsIgnorePattern: "^_" }],
  // A type parameter of an exported function, or of a public method of an exported class, is
  // inferred from a required argument (`inferred.ts`): no caller names a type its value does
  // not have.
  [`poyetik/${INFERRED_RULE}`]: "error",
  // Code that ships imports no test code (`imports.ts`), test code and the runners' configurations apart.
  [`poyetik/${TEST_CODE_RULE}`]: "error",
};

/**
 * The files allowed to call `fetch`: each package's one helper, which checks the status
 * of every response before returning it (and is tested to). Nowhere else.
 */
export const FETCH_HELPERS: readonly string[] = ["**/fetch.ts"];

/**
 * The test code of a package, whatever its framework: its unit tests and end-to-end tests,
 * with their helpers, fixtures and pages, and the helpers they share (`testing/`), where the
 * timers of a sleep ({@link SLEEP_GLOBALS}) and their modules ({@link SLEEP_IMPORTS}) are
 * refused, and which nothing else imports (`imports.ts`, which derives its matcher from these
 * globs: each is a folder's or a file name's, the only forms it reads).
 */
export const TEST_FILES: readonly string[] = ["**/test/**", "**/testing/**", "**/e2e/**", "**/*.test.*", "**/*.spec.*"];

/**
 * The configurations of the test runners, which wire the test code they run and ship
 * nothing: each may import test code, which nothing else but test code may
 * ({@link TEST_FILES}, `imports.ts`):
 * - each package's Playwright configuration, which reads its matrix of projects or fixtures;
 * - the fixture builds a package's Playwright configuration alone builds and serves, each by
 *   its file name in any package, which only the roadmap holds (the tree's files of each name
 *   are listed, and run by their package's Playwright configuration: `linted.test.ts`): the
 *   page of the fixture board (`astro.fixture.config.mjs`), and the page of two boards
 *   (`astro.extra.config.mjs`), each built from end-to-end fixture boards into a directory of
 *   its own.
 */
export const RUNNER_CONFIGS: readonly string[] = ["**/playwright.config.ts", "**/astro.fixture.config.mjs", "**/astro.extra.config.mjs"];

/**
 * The files of test code allowed a timer, each reviewed for its reason; nowhere else in
 * test code:
 * - the playground's readings of the audio clock in the end-to-end tests (`clockSamples`),
 *   spaced by the page's own timers: what it measures is how the browser reports the clock
 *   between two readings apart in time, which no event marks, and every reading is bounded
 *   (it tries a fixed number of times, then fails naming what it read).
 */
export const TIMED_WAITS: readonly string[] = ["**/e2e/audio-clock.ts"];

/**
 * The files allowed to read a clock, each for its reason; nowhere else (tests are
 * deterministic, CLAUDE.md):
 * - the bench page's timing module, for the wall-time benchmarks of spec/benchmarks.md,
 *   asserted only as upper bounds with a derived margin, in the end-to-end tests;
 * - the roadmap command's entry point, which stamps today's date on what it changes (its
 *   tests give it a fixed date).
 */
export const CLOCK_READERS: readonly string[] = ["**/e2e/site/timing.ts", "**/src/cli/bin.ts"];

/**
 * The files allowed to read an audio context's clock (`currentTime`): each package's one
 * checked reader, which returns no time where the browser reports a non-finite clock, so
 * that whoever schedules on it handles that absence (the playground's `audioTime`). Nowhere
 * else in the package.
 */
export const AUDIO_CLOCK_READERS: readonly string[] = ["**/audio-clock.ts"];

/**
 * The files allowed to name a package's manifest ({@link MANIFEST_SYNTAX}): the one reader,
 * `@poyetik/config`'s `manifest.ts`, which hands out named fields and never the version,
 * exempt only in the configuration of that package's own directory ({@link CONFIG_DIRECTORY}),
 * so that a root `manifest.ts` of another package is linted like any file. Nowhere else.
 */
export const MANIFEST_READERS: readonly string[] = ["manifest.ts"];

/** The directory of `@poyetik/config`, the one whose configuration exempts {@link MANIFEST_READERS}. */
const CONFIG_DIRECTORY = import.meta.dirname;

/**
 * The code of the packages that drive a WebAssembly module (each binding's `ts/`, what it
 * ships): a call into the module by `Reflect.apply` stays inside the driver's boundary
 * helper (`exported…`), which checks the export and runs the call through the driver's
 * guard, so that no call escapes the failure handling a driver documents (a `VisualTrap`,
 * the instance never called again). A driver of another package's own may not call around
 * it either.
 */
export const MODULE_DRIVERS: readonly string[] = ["ts/**/*.ts"];

/**
 * The shared configuration, for the package in `directory` (its `import.meta.dirname`),
 * ignoring `ignores` (build outputs and reports, relative to it), with the package's
 * `extra` configuration objects appended last.
 */
export function strict(directory: string, ignores: readonly string[], ...extra: readonly Config[]): Config[] {
  return defineConfig(
    { ignores: [...ignores, "coverage", "reports", ".stryker-tmp", "playwright-report", "test-results"] },
    // No inline `eslint-disable` comments: a rule is either respected or changed here, for everyone.
    { linterOptions: { noInlineConfig: true, reportUnusedDisableDirectives: "error" } },
    js.configs.recommended,
    jsdoc.configs["flat/recommended-typescript-error"],
    tseslint.configs.strictTypeChecked,
    tseslint.configs.stylisticTypeChecked,
    {
      languageOptions: {
        parserOptions: { projectService: true, tsconfigRootDir: directory },
        // The global objects, so that `no-restricted-globals` sees a global reached through them.
        globals: { window: "readonly", self: "readonly" },
      },
      plugins: { poyetik: { rules: { [INFERRED_RULE]: inferredRule, [TEST_CODE_RULE]: testCodeRule(TEST_FILES) } } },
      rules: RULES,
    },
    // Test code, and the configurations of its runners, may import test code.
    { files: [...TEST_FILES, ...RUNNER_CONFIGS], rules: { [`poyetik/${TEST_CODE_RULE}`]: "off" } },
    // Test code refuses the timers of a sleep too, and their modules.
    { files: [...TEST_FILES], rules: { "no-restricted-globals": globals() } },
    { files: [...TEST_FILES], ignores: [...TIMED_WAITS], rules: { "no-restricted-imports": ["error", { paths: SLEEP_IMPORTS }] } },
    // The checked helper itself calls `fetch`; one in test code still refuses a sleep (the entry after).
    { files: [...FETCH_HELPERS], rules: { "no-restricted-globals": globals("fetch", "timers") } },
    // Each inner array is an intersection: a file that matches both the helper and the tests.
    { files: FETCH_HELPERS.flatMap((helper) => TEST_FILES.map((tests) => [helper, tests])), rules: { "no-restricted-globals": globals("fetch") } },
    // A reviewed timed wait may run a timer: `fetch` stays refused.
    { files: [...TIMED_WAITS], rules: { "no-restricted-globals": globals("timers") } },
    // A clock reader may read a clock: every other restriction of the two rules stays.
    { files: [...CLOCK_READERS], rules: restrictions("clock reader") },
    // An audio clock reader may read an audio clock: every other restriction stays.
    { files: [...AUDIO_CLOCK_READERS], rules: restrictions("audio clock reader") },
    // The manifest reader may name a package's manifest, in its own package only: every other
    // restriction stays.
    ...(path.resolve(directory) === CONFIG_DIRECTORY ? [{ files: [...MANIFEST_READERS], rules: restrictions("manifest reader") }] : []),
    // A module driver's code calls a module's export only through its boundary helper.
    { files: [...MODULE_DRIVERS], rules: restrictions("module driver") },
    ...extra,
  );
}
