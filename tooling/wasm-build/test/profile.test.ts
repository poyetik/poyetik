import { describe, expect, test } from "vitest";
import { COUNTER, InstrumentError } from "../src/instrument.ts";
import { profile, ProfileError } from "../src/profile.ts";
import { assemble, leb, name, type Func } from "../src/testing/assemble.ts";

/**
 * Four functions, each counted by hand: `pick(c)` runs `local.get`, `if`, then `i32.const`
 * when c is not 0 (3), else `i32.const`, `i32.const`, `i32.add` (5); `twice()` runs
 * `i32.const` and `call` (2), then `pick(0)`; `three()` and `other()` each run three
 * `i32.const` and three `drop`s (6).
 */
const FUNCTIONS: readonly Func[] = [
  { params: 1, result: true, locals: [0x00], code: [0x20, 0x00, 0x04, 0x7f, 0x41, 0x0a, 0x05, 0x41, 0x14, 0x41, 0x01, 0x6a, 0x0b, 0x0b], exported: "pick" },
  { params: 0, result: true, locals: [0x00], code: [0x41, 0x00, 0x10, 0x00, 0x0b], exported: "twice" },
  { params: 0, result: false, locals: [0x00], code: [0x41, 0x01, 0x1a, 0x41, 0x02, 0x1a, 0x41, 0x03, 0x1a, 0x0b], exported: "three" },
  { params: 0, result: false, locals: [0x00], code: [0x41, 0x01, 0x1a, 0x41, 0x02, 0x1a, 0x41, 0x03, 0x1a, 0x0b], exported: "other" },
];

/** Runs `calls` in order on a fresh instance of `instrumented` and returns the instructions counted. */
function counted(instrumented: Uint8Array<ArrayBuffer>, calls: readonly (readonly [string, ...number[]])[]): bigint {
  const { exports } = new WebAssembly.Instance(new WebAssembly.Module(instrumented), {});
  const counter = exports[COUNTER];
  if (!(counter instanceof WebAssembly.Global)) {
    throw new Error("not instrumented");
  }
  for (const [called, ...args] of calls) {
    const func = exports[called];
    if (typeof func !== "function") {
      throw new Error(`no function ${called}`);
    }
    Reflect.apply(func, undefined, args);
  }
  const value: unknown = counter.value;
  return typeof value === "bigint" ? value : -1n;
}

/** The module, with a name section naming the functions of `names` by index. */
function withNames(names: readonly (readonly [number, string])[]): Uint8Array<ArrayBuffer> {
  const entries = names.flatMap(([index, text]) => [...leb(index), ...name(text)]);
  const subsection = [...leb(names.length), ...entries];
  return assemble({ functions: FUNCTIONS, custom: ["name", [0x01, ...leb(subsection.length), ...subsection]] });
}

describe("profile", () => {
  test("gives each function's own count, the most first, ties by index, the functions that ran none left out, and the total", () => {
    const calls = [["other"], ["twice"], ["three"], ["pick", 1]] as const;
    expect(profile(assemble({ functions: FUNCTIONS }), (instrumented) => counted(instrumented, calls))).toStrictEqual({
      total: 22n,
      functions: [
        { index: 0, name: undefined, instructions: 8n },
        { index: 2, name: undefined, instructions: 6n },
        { index: 3, name: undefined, instructions: 6n },
        { index: 1, name: undefined, instructions: 2n },
      ],
    });
  });
  test("sums to the whole module's count on every work, each function's share as counted by hand", () => {
    const works: readonly (readonly (readonly [string, ...number[]])[])[] = [[], [["pick", 0]], [["twice"], ["twice"]], [["three"], ["other"], ["pick", 7]]];
    const shares = [
      [0n, 0n, 0n, 0n],
      [5n, 0n, 0n, 0n],
      [10n, 4n, 0n, 0n],
      [3n, 0n, 6n, 6n],
    ];
    works.forEach((calls, work) => {
      const found = profile(assemble({ functions: FUNCTIONS }), (instrumented) => counted(instrumented, calls));
      const byIndex = [0, 1, 2, 3].map((index) => found.functions.find((entry) => entry.index === index)?.instructions ?? 0n);
      expect(byIndex).toStrictEqual(shares[work]);
      expect(found.total).toBe(byIndex.reduce((sum, share) => sum + share, 0n));
    });
  });
  test("names each function as the name section does, a function it does not name undefined", () => {
    const found = profile(withNames([[0, "pick"], [1, "_RNvCs_twice"]]), (instrumented) => counted(instrumented, [["twice"], ["three"]]));
    expect(found.functions).toStrictEqual([
      { index: 2, name: undefined, instructions: 6n },
      { index: 0, name: "pick", instructions: 5n },
      { index: 1, name: "_RNvCs_twice", instructions: 2n },
    ]);
  });
  test("refuses a work that changes from one run to the next, naming both sums", () => {
    let runs = 0;
    const changing = (instrumented: Uint8Array<ArrayBuffer>): bigint => {
      runs += 1;
      return counted(instrumented, [["pick", runs === 1 ? 0 : 1]]);
    };
    expect(() => profile(assemble({ functions: FUNCTIONS }), changing)).toThrow(
      new ProfileError("the counts of the functions sum to 3 instructions, not the whole module's 5: the work counted differs from one run to the next"),
    );
    expect(runs).toBe(5);
    expect(new ProfileError("x").name).toBe("ProfileError");
  });
  test("refuses a module it cannot instrument, before any work", () => {
    let runs = 0;
    expect(() =>
      profile(new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]), () => {
        runs += 1;
        return 0n;
      }),
    ).toThrow(new InstrumentError("the module exports nothing"));
    expect(runs).toBe(0);
  });
});
