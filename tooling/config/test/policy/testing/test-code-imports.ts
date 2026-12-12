// Test code opening test code, in each form: accepted.
import "../test/a.ts";
export * from "./b.test.ts";

/** A test module, loaded at run time. */
export const loaded: unknown = await import("../e2e/c.ts");
