// Code that is no test code, opening test code in each form the rule reads: each is refused.
import "./testing/a.ts";
export * from "../test/b.ts";

export type { Helper } from "@poyetik/x/testing/c";

/** A test module, loaded at run time. */
export const loaded: unknown = await import("./e2e/d.ts");

/** A test module, as a URL a bundler follows. */
export const url = new URL("./e.test.ts", import.meta.url);

/** A barrel of test code, by a package's subpath with a query. */
export const asset: unknown = await import("@poyetik/x/testing?url");

/** A subpath import, whose target only a package's imports field says. */
export const aliased: unknown = await import("#testing/a");
