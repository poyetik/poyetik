import { expect, test } from "vitest";
import { ABI_VERSION } from "../ts/abi.ts";
import { engineFunctions, handMadeModule } from "./fixtures.ts";

/** Calls the export `name` of `instance` with no argument, as JavaScript receives its answer. */
function answer(instance: WebAssembly.Instance, name: string): unknown {
  const exported = instance.exports[name];
  return typeof exported === "function" ? Reflect.apply(exported, undefined, []) : undefined;
}

test("encodes every answer an i32 holds, each sign at the edges of LEB128's bytes", () => {
  // The edges of signed LEB128: 63 and -64 in one byte, 64 and -65 in two, 8191 and -8192 in
  // two, 8192 and -8193 in three; and the ends of the type.
  const answers = [0, 1, -1, 63, -64, 64, -65, 8191, -8192, 8192, -8193, 2 ** 31 - 1, -(2 ** 31)];
  for (const value of answers) {
    const functions = engineFunctions().map((func) => (func.name === "engine_channels" ? { ...func, body: { i32: value } } : func));
    const instance = new WebAssembly.Instance(handMadeModule({ memory: true, functions }), {});
    expect(answer(instance, "engine_channels"), String(value)).toBe(value);
  }
});

test("imports one function from env, f, and exports each of its own after it", () => {
  const imports = handMadeModule({ memory: true, imports: true, functions: engineFunctions() });
  expect(WebAssembly.Module.imports(imports)).toStrictEqual([{ module: "env", name: "f", kind: "function" }]);
  const instance = new WebAssembly.Instance(imports, { env: { f: () => undefined } });
  expect([answer(instance, "engine_abi_version"), answer(instance, "engine_lookahead_pending")]).toStrictEqual([ABI_VERSION, 0]);
});

test("imports nothing unless asked, said or not", () => {
  for (const imports of [false, undefined]) {
    const module = handMadeModule(imports === undefined ? { memory: true, functions: engineFunctions() } : { memory: true, imports, functions: engineFunctions() });
    expect(WebAssembly.Module.imports(module), String(imports)).toStrictEqual([]);
    const instance = new WebAssembly.Instance(module, {});
    expect([answer(instance, "engine_abi_version"), answer(instance, "engine_lookahead_pending")], String(imports)).toStrictEqual([ABI_VERSION, 0]);
  }
});
