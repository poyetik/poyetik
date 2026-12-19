import path from "node:path";
import { ESLint, Linter, type Rule } from "eslint";
import tseslint from "typescript-eslint";
import { beforeAll, expect, test } from "vitest";
import { INFERRED_RULE, inferredMessage, inferredRule } from "../inferred.ts";

/** Whether `value` is a rule module: an object with a `create` function. */
function isRule(value: unknown): value is Rule.RuleModule {
  return typeof value === "object" && value !== null && "create" in value && typeof value.create === "function";
}

/** The policy's plugin entry `name` in `config`, as ESLint resolved it, or undefined. */
function pluginRule(config: unknown, name: string): unknown {
  const plugins: unknown = typeof config === "object" && config !== null ? Reflect.get(config, "plugins") : undefined;
  const poyetik: unknown = typeof plugins === "object" && plugins !== null ? Reflect.get(plugins, "poyetik") : undefined;
  const rules: unknown = typeof poyetik === "object" && poyetik !== null ? Reflect.get(poyetik, "rules") : undefined;
  return typeof rules === "object" && rules !== null ? Reflect.get(rules, name) : undefined;
}

/**
 * The rule as ESLint loads it, through this package's eslint.config.js, which calls `strict`
 * as every package's does: the instance every package lints with, so that these tests run
 * the rule the policy ships: the very instance the tests import, since they run under Node's
 * own loader, never Vite's module runner (`vitest.config.ts`).
 */
let shipped: Rule.RuleModule | undefined;

beforeAll(async () => {
  const eslint = new ESLint({ cwd: path.join(import.meta.dirname, "..") });
  const rule = pluginRule(await eslint.calculateConfigForFile(path.join(import.meta.dirname, "..", "eslint.ts")), INFERRED_RULE);
  if (!isRule(rule)) {
    throw new Error("the shared configuration has no rule poyetik/inferred-type-parameters");
  }
  shipped = rule;
}, 60_000);

/**
 * What `rule` reports in `code`, a file named `file`: each type parameter no required argument
 * carries, as `<callable>: <parameter>`.
 */
function reported(rule: Rule.RuleModule, code: string, file: string): string[] {
  const linter = new Linter({ configType: "flat" });
  const messages = linter.verify(
    code,
    { files: ["**/*.ts", "**/*.tsx"], languageOptions: { parser: tseslint.parser }, plugins: { poyetik: { rules: { [INFERRED_RULE]: rule } } }, rules: { [`poyetik/${INFERRED_RULE}`]: "error" } },
    file,
  );
  return messages.map(({ ruleId, message }) => {
    const named = /^Infer `([^`]+)` of `([^`]+)` from/u.exec(message);
    if (ruleId !== `poyetik/${INFERRED_RULE}` || named === null) {
      throw new Error(`not the rule's message: ${message}`);
    }
    const [, parameter = "", callable = ""] = named;
    expect(message).toBe(inferredMessage(parameter, callable));
    return `${callable}: ${parameter}`;
  });
}

/** The rule ESLint loaded, refused while the load has not run. */
function loaded(): Rule.RuleModule {
  if (shipped === undefined) {
    throw new Error("the shipped rule was never loaded");
  }
  return shipped;
}

/** What the shipped rule reports in `code`. */
function found(code: string, file = "probe.ts"): string[] {
  return reported(loaded(), code, file);
}

test("loads the shipped rule, the very one the tests import", () => {
  expect(shipped).toBe(inferredRule);
  const rule = loaded();
  // A problem, taking no option (ESLint refuses one given), described as the policy states it.
  expect(rule.meta).toStrictEqual({
    type: "problem",
    schema: [],
    docs: { description: "Infer every type parameter of an exported callable from a required argument." },
  });
});

test("refuses a type parameter no required argument carries, in every exported callable", () => {
  expect(
    found(`
      export function optional<T>(rate: number, value?: T): T | number { return value ?? rate; }
      export function defaulted<T>(value: T | number = 0): T | number { return value; }
      export function defaultedAlone<T>(values: T[] = []): T[] { return values; }
      export function rest<T>(...values: T[]): T[] { return values; }
      export function returned<T>(text: string): T[] { return [text].flatMap(() => []); }
      export function self<T>(this: T, text: string): string { return text; }
      export function untyped<T>(value): T { return value; }
      export default function <T>(text?: T): string { return String(text); }
      export const arrow = <T>(text?: T): string => String(text);
      export const expression = function <T>(text?: T): string { return String(text); };
      export class Holder {
        static make<T>(text?: T): string { return String(text); }
        take<T>(text?: T): string { return String(text); }
        public named<T>(text?: T): string { return String(text); }
        ["computed"]<T>(text?: T): string { return String(text); }
      }
      export default class { take<T>(text?: T): string { return String(text); } }
    `),
  ).toStrictEqual([
    "optional: T",
    "defaulted: T",
    "defaultedAlone: T",
    "rest: T",
    "returned: T",
    "self: T",
    "untyped: T",
    "default: T",
    "arrow: T",
    "expression: T",
    "Holder.make: T",
    "Holder.take: T",
    "Holder.named: T",
    'Holder.["computed"]: T',
    "default.take: T",
  ]);
});

test("refuses a parameter a required argument carries only beside what a caller may pass instead", () => {
  expect(
    found(`
      export function absent<O>(rate: number, output: O | undefined): O | number { return output ?? rate; }
      export function empty<O>(rate: number, output: O | null): O | number { return output ?? rate; }
      export function other<O>(output: O | string): O | string { return output; }
      export function deep<O>(outputs: readonly (O | undefined)[]): O[] { return []; }
      export function blocked<O>(output: NoInfer<O>): O { return output; }
      export function property<O>({ output }: { output?: O }): O | undefined { return output; }
      export function method<O>(source: { make?(): O }): O | undefined { return source.make?.(); }
      export function element<O>(pair: [number, O?]): O | undefined { return pair[1]; }
      export function member<O>(pair: [rate: number, output?: O]): O | undefined { return pair[1]; }
      export function mapped<O>(outputs: { [K in "a" | "b"]?: O }): O | undefined { return outputs.a; }
      export function marked<O>(outputs: { [K in "a" | "b"]+?: O }): O | undefined { return outputs.a; }
    `),
  ).toStrictEqual(["absent: O", "empty: O", "other: O", "deep: O", "blocked: O", "property: O", "method: O", "element: O", "member: O", "mapped: O", "marked: O"]);
});

test("reads a callable exported by a list or as the default, by its local name", () => {
  expect(
    found(`
      function load<O>(rate: number, output?: O): O | number { return output ?? rate; }
      function read<O>(rate: number, output?: O): O | number { return output ?? rate; }
      const open = <O>(rate: number, output?: O): O | number => output ?? rate;
      const kept = <O>(rate: number, output?: O): O | number => output ?? rate, other = <O>(output?: O): O | undefined => output;
      class Stage { take<T>(text?: T): string { return String(text); } }
      function unlisted<O>(output?: O): O | undefined { return output; }
      export { load, read as reader, kept, Stage };
      export { unlisted as remote } from "./elsewhere.ts";
      function declared<O>(output?: O): O | undefined { return output; }
      declare module "./elsewhere.ts" { export { declared }; }
      export default open;
    `),
  ).toStrictEqual(["load: O", "read: O", "open: O", "kept: O", "Stage.take: T"]);
});

test("reads a default exported expression and an initializer wrapped in parentheses or satisfies", () => {
  expect(
    found(`
      export default <T>(text?: T): string => String(text);
      export const wrapped = (<T>(text?: T): string => String(text));
      export const checked = (<T>(text?: T): string => String(text)) satisfies (text?: never) => string;
    `),
  ).toStrictEqual(["default: T", "wrapped: T", "checked: T"]);
  expect(found("export default (function <T>(text?: T): string { return String(text); });")).toStrictEqual(["default: T"]);
  expect(found("const rate = 1;\nexport default rate;\nexport default 2;")).toStrictEqual([]);
  // A default exported string names no callable, even one of the same text.
  expect(found('function kept<T>(text?: T): string { return String(text); }\nexport default "kept";')).toStrictEqual([]);
});

test("reads a variable's declared function type and an alias of a local function, as a caller calls them", () => {
  expect(
    found(`
      export let later: <T>(text?: T) => string;
      export const loadPatch: <O>(rate: number, output?: O) => O | number = (rate, output) => output ?? rate;
      export const typed: { <S>(rate: number, stage?: S): S | number } = (rate) => rate;
      function load<A>(rate: number, output?: A): A | number { return output ?? rate; }
      export const alias = load;
      const arrow = <B>(text?: B): string => String(text);
      export const again = (arrow);
      export const twice = again;
    `),
  ).toStrictEqual(["later: T", "loadPatch: O", "typed: S", "alias: A", "again: B", "twice: B"]);
  // The declared type is what a caller calls, whatever the initializer declares; an alias of
  // overloads reads the overloads, never the implementation; an alias of a name the file does
  // not declare as a callable, or that names itself, reads nothing.
  expect(
    found(`
      export const carried: <T>(value: T) => T = <U>(value?: U) => value as U;
      export const members: { <T>(value: T): T; size: number; make<U>(value?: U): U } = Object.assign(<T>(value: T) => value, { size: 1, make: <U>(value?: U) => value as U });
      function open(rate: number): number;
      function open<O>(rate: number, output: O): O;
      function open<O>(rate: number, output?: O): O | number { return output ?? rate; }
      export const opened = open;
      interface Shape { size: number }
      export const counted = value;
      const value: Shape = { size: 1 };
      export const imported = parse;
      export default function (rate: number): number { return rate; }
      export const self = self;
      export const one = two, two = one;
    `),
  ).toStrictEqual([]);
});

test("reads a file of JSX as the compiler does, by its name", () => {
  // Read as plain TypeScript, the apostrophe of the text opens a string that swallows the
  // next function: the file's name decides how it parses.
  expect(
    found(
      `
      export function Panel(): unknown { return <p>it's {"a"} test</p>; }
      export function late<T>(text?: T): string { return String(text); }
    `,
      "probe.tsx",
    ),
  ).toStrictEqual(["late: T"]);
});

test("accepts a type parameter a required argument carries, however deep in its type", () => {
  expect(
    found(`
      export function direct<T>(value: T): T { return value; }
      export function element<T>(values: readonly T[]): T[] { return [...values]; }
      export function callback<T>(make: () => T): T { return make(); }
      export function record<K extends string>(keys: Readonly<Record<K, number>>): K[] { return []; }
      export function second<A, B>(first: A, other: B): [A, B] { return [first, other]; }
      export function plain(rate: number): number { return rate; }
      export const arrow = <T>(value: T): T => value;
      export class Holder { static make<T>(value: T): T { return value; } }
      export function either<T>(value: T | readonly T[]): T[] { return []; }
      export function named<T>({ output }: { output: T }): T { return output; }
      export function made<T>(source: { make(): T }): T { return source.make(); }
      export function pair<T>(values: [number, T]): T { return values[1]; }
      export function labeled<T>(values: [rate: number, value: T]): T { return values[1]; }
      export function required<T>(values: { [K in "a"]-?: T }): T { return values.a; }
      export function each<T>(values: { [K in "a"]: T }): T { return values.a; }
      export function both<T>(source: { make?(): T; value: T }): T { return source.value; }
    `),
  ).toStrictEqual([]);
});

test("names each type parameter apart, a carried one and a free one of one signature", () => {
  expect(found("export function mixed<A, B>(first: A, other?: B): A { return first; }")).toStrictEqual(["mixed: B"]);
  // A name that only looks like the parameter's, qualified or as a value, carries nothing.
  expect(found("export function look<T>(value: Space.T, other: typeof T): void {}")).toStrictEqual(["look: T"]);
});

test("reads no implementation behind overloads, each overload instead", () => {
  expect(
    found(`
      export function stage(rate: number): number;
      export function stage<O>(rate: number, output: O): O;
      export function stage<O>(rate: number, output?: O): O | number { return output ?? rate; }
      export function free(rate: number): number;
      export function free<O>(rate: number, output?: O): O | number;
      export function free<O>(rate: number, output?: O): O | number { return output ?? rate; }
      export class Holder {
        load(rate: number): number;
        load<O>(rate: number, output: O): O;
        load<O>(rate: number, output?: O): O | number { return output ?? rate; }
        static open(rate: number): number;
        open<O>(rate: number, output?: O): O | number { return output ?? rate; }
      }
    `),
  ).toStrictEqual(["free: O", "Holder.open: O"]);
  // A default export's overloads have no name: its implementation, unnamed too, is not read.
  expect(
    found(`
      export default function (rate: number): number;
      export default function <O>(rate: number, output: O): O;
      export default function <O>(rate: number, output?: O): O | number { return output ?? rate; }
    `),
  ).toStrictEqual([]);
});

test("reads no callable that is not exported, nor a method that is not public or of a class a constant holds", () => {
  expect(
    found(`
      function local<T>(text?: T): string { return String(text); }
      local("a statement that holds no modifier");
      const arrow = <T>(text?: T): string => String(text);
      class Local { take<T>(text?: T): string { return String(text); } }
      export class Holder {
        private hidden<T>(text?: T): string { return String(text); }
        protected inherited<T>(text?: T): string { return String(text); }
        #own<T>(text?: T): string { return String(text); }
        constructor(readonly rate: number) {}
      }
      export interface Shape { take<T>(text?: T): string }
      export const value = 1, missing;
      export const Made = class <T> { take(): T | undefined { return undefined; } };
    `),
  ).toStrictEqual([]);
});

test("reports each finding at its parameter's name, with the policy's message", () => {
  const rule = loaded();
  const linter = new Linter({ configType: "flat" });
  const messages = linter.verify(
    "const rate = 1;\nexport function loaded<Stage>(output?: Stage): Stage | number {\n  return output ?? rate;\n}\n",
    { files: ["**/*.ts"], languageOptions: { parser: tseslint.parser }, plugins: { poyetik: { rules: { [INFERRED_RULE]: rule } } }, rules: { [`poyetik/${INFERRED_RULE}`]: "error" } },
    "probe.ts",
  );
  expect(messages.map(({ ruleId, message, line, column, endLine, endColumn }) => ({ ruleId, message, line, column, endLine, endColumn }))).toStrictEqual([
    {
      ruleId: "poyetik/inferred-type-parameters",
      message: inferredMessage("Stage", "loaded"),
      line: 2,
      column: 24,
      endLine: 2,
      endColumn: 29,
    },
  ]);
  expect(inferredMessage("O", "loadPatch")).toBe(
    "Infer `O` of `loadPatch` from a required argument, or split the signature into overloads that name it only where one carries it, so that no caller names a type its value does not have.",
  );
});

test("the shared configuration, loaded as ESLint loads a package's, refuses it and accepts its overloads", async () => {
  // This package's own eslint.config.js, which calls `strict` as every package's does, loaded by
  // ESLint itself: the rule is wired into the policy every package lints with.
  const eslint = new ESLint({ cwd: path.join(import.meta.dirname, ".."), ignore: false });
  const [result] = await eslint.lintFiles([path.join(import.meta.dirname, "policy", "uninferred.ts")]);
  expect(result?.messages.map(({ ruleId, line }) => ({ ruleId, line }))).toStrictEqual([{ ruleId: "poyetik/inferred-type-parameters", line: 8 }]);
}, 60_000);
