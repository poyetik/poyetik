// The limits the oracle shares with the engine, tied to their source: the Rust constants
// and the corpus README, read as text. A change on either side fails here until the other
// follows.
import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { MAX_CASE_BYTES, MAX_EXPECTATIONS_BYTES, MAX_REFERENCES_BYTES, MAX_VISUAL_REFERENCES_BYTES, MAX_WAV_BYTES } from "../src/cli.ts";
import { FULL_SIDE, MAX_IMAGE_PIXELS, MAX_IMAGE_SIDE, MAX_IMAGES, MAX_IMAGES_PER_SECOND, MAX_RENDERED_PIXELS, MAX_VISUAL_CASE_BYTES } from "../src/visual-inputs.ts";
import { MAX_RATE, MIN_RATE } from "../src/inputs.ts";
import { ADAPTIVITY, CEILING_DBTP, FAST_RELEASE_DIVISOR, RELEASE_MS } from "../src/limited.ts";
import { inCheckout } from "@poyetik/config/checkout";

/** A file of the repository, found by walking up: the tests also run from a copy of the package, deeper in the repository. */
function repositoryText(path: string): string {
  return readFileSync(inCheckout(path, new URL(import.meta.url)), "utf8");
}

/**
 * The value of the Rust constant `name` in `source`, written as a number with `_` separators,
 * a product of such numbers, or a power of two (`1 << 25`).
 */
function rustConstant(source: string, name: string): number {
  const match = new RegExp(`^ *pub const ${name}: (?:u32|u64|usize) = (?:([0-9_]+(?: \\* [0-9_]+)*)|1 << ([0-9]+));$`, "m").exec(source);
  if (match?.[2] !== undefined) {
    return 2 ** Number(match[2]);
  }
  if (match?.[1] === undefined) {
    throw new Error(`no constant ${name}`);
  }
  return match[1].split(" * ").reduce((product, factor) => product * Number(factor.replaceAll("_", "")), 1);
}

/** A decimal number as Rust writes a `Binary64` literal: an optional sign, digits, an optional fraction. */
const DECIMAL = "(-?[0-9]+(?:\\.[0-9]+)?)";

/**
 * The value of the constant `name` of `source`, written `const <name>: Binary64 = Binary64::new(<number>);`,
 * private or public, and declared once: a second constant of that name, which another module could hold,
 * is refused rather than one of them read.
 */
function binary64Constant(source: string, name: string): number {
  const matches = [...source.matchAll(new RegExp(`^ *(?:pub )?const ${name}: Binary64 = Binary64::new\\(${DECIMAL}\\);$`, "gm"))];
  if (matches.length > 1) {
    throw new Error(`constant ${name} declared more than once`);
  }
  const value = matches[0]?.[1];
  if (value === undefined) {
    throw new Error(`no constant ${name}`);
  }
  return Number(value);
}

/**
 * The value of the field `field` of the associated constant `name` of `source`, written
 * `pub const <name>: Self = Self {`, one `<field>: Binary64::new(<number>),` per line, then
 * `};`: read within that block only, so that a field of another constant is never taken, and declared
 * once: a second block of that name, which another type could hold, is refused rather than one read.
 */
function binary64Field(source: string, name: string, field: string): number {
  const opening = `pub const ${name}: Self = Self {\n`;
  const start = source.indexOf(opening);
  const end = source.indexOf("};", start);
  if (start === -1 || end === -1) {
    throw new Error(`no constant ${name}`);
  }
  if (source.includes(opening, start + opening.length)) {
    throw new Error(`constant ${name} declared more than once`);
  }
  const match = new RegExp(`^ *${field}: Binary64::new\\(${DECIMAL}\\),$`, "m").exec(source.slice(start + opening.length, end));
  if (match?.[1] === undefined) {
    throw new Error(`no field ${field} of ${name}`);
  }
  return Number(match[1]);
}

test("judges a protected case at the limiter's default ceiling and release, and its fast release stage", () => {
  // Every protected case uses the default settings (decision 12): the oracle's plan of a
  // limited sine reads the ceiling, the release, its adaptivity and the fast stage's divisor
  // from these, so a change of either side fails here until the other follows.
  const limiter = repositoryText("crates/audio-core/src/limiter.rs");
  expect(CEILING_DBTP).toBe(binary64Field(limiter, "DEFAULT", "ceiling"));
  expect(RELEASE_MS).toBe(binary64Field(limiter, "DEFAULT", "release"));
  expect(ADAPTIVITY).toBe(binary64Field(limiter, "DEFAULT", "adaptivity"));
  expect(FAST_RELEASE_DIVISOR).toBe(binary64Constant(limiter, "FAST_RELEASE_DIVISOR"));
  expect([CEILING_DBTP, RELEASE_MS, ADAPTIVITY, FAST_RELEASE_DIVISOR]).toStrictEqual([-1, 100, 0.5, 10]);
});

test("reads a Binary64 constant or a field of a constant block, and refuses every other form", () => {
  const block = "impl X {\n    pub const DEFAULT: Self = Self {\n        low: Binary64::new(-1.0),\n        high: Binary64::new(2.5),\n    };\n    pub const OTHER: Self = Self {\n        wide: Binary64::new(7.0),\n    };\n}";
  expect([binary64Field(block, "DEFAULT", "low"), binary64Field(block, "DEFAULT", "high"), binary64Field(block, "OTHER", "wide")]).toStrictEqual([-1, 2.5, 7]);
  expect(() => binary64Field(block, "DEFAULT", "wide")).toThrow(new Error("no field wide of DEFAULT"));
  expect(() => binary64Field(block, "MISSING", "low")).toThrow(new Error("no constant MISSING"));
  expect(() => binary64Field(`${block}\nimpl Y {\n    pub const DEFAULT: Self = Self {\n        low: Binary64::new(3.0),\n    };\n}`, "DEFAULT", "low")).toThrow(
    new Error("constant DEFAULT declared more than once"),
  );
  expect(() => binary64Field("pub const DEFAULT: Self = Self {\n    low: Binary64::new(-1.0),\n", "DEFAULT", "low")).toThrow(new Error("no constant DEFAULT"));
  expect(() => binary64Field("pub const DEFAULT: Self = Self {\n    low: Binary64::new(1.0 / 2.0),\n};", "DEFAULT", "low")).toThrow(new Error("no field low of DEFAULT"));
  expect(() => binary64Field("pub const DEFAULT: Self = Self {\n    low: Binary64::new(1.0)\n};", "DEFAULT", "low")).toThrow(new Error("no field low of DEFAULT"));
  expect(binary64Constant("const D: Binary64 = Binary64::new(10.0);", "D")).toBe(10);
  expect(binary64Constant("    pub const D: Binary64 = Binary64::new(-0.25);", "D")).toBe(-0.25);
  expect(() => binary64Constant("const D: Binary64 = Binary64::new(10.0 * 2.0);", "D")).toThrow(new Error("no constant D"));
  expect(() => binary64Constant("const D: f64 = 10.0;", "D")).toThrow(new Error("no constant D"));
  expect(() => binary64Constant("const DD: Binary64 = Binary64::new(1.0);", "D")).toThrow(new Error("no constant D"));
  expect(() => binary64Constant("const D: Binary64 = Binary64::new(10.0);\nmod inner {\n    const D: Binary64 = Binary64::new(2.0);\n}", "D")).toThrow(
    new Error("constant D declared more than once"),
  );
});

test("reads case and references files with audio-cli's limits", () => {
  const cli = repositoryText("crates/audio-cli/src/cli.rs");
  expect(MAX_CASE_BYTES).toBe(rustConstant(cli, "MAX_CASE_BYTES"));
  expect(MAX_REFERENCES_BYTES).toBe(rustConstant(cli, "MAX_REFERENCES_BYTES"));
  expect([MAX_CASE_BYTES, MAX_REFERENCES_BYTES]).toStrictEqual([65_536, 1_048_576]);
});

test("states every limit of its reading in the corpus README", () => {
  expect(repositoryText("conformance/README.md")).toContain(
    "a case file holds at most 64 KiB, a patch file 16 MiB (the limit of the patch format), `references.json` 1 MiB, `expectations.json` 1 MiB, an exported WAV file 4 GiB + 7 bytes (what its 32-bit RIFF size can declare)",
  );
  expect([MAX_EXPECTATIONS_BYTES, MAX_WAV_BYTES]).toStrictEqual([1_048_576, 4_294_967_303]);
});

test("accepts the engine's range of sample rates", () => {
  const rate = repositoryText("crates/audio-core/src/rate.rs");
  expect([MIN_RATE, MAX_RATE]).toStrictEqual([rustConstant(rate, "MIN"), rustConstant(rate, "MAX")]);
});

test("reads the constants it compares", () => {
  expect(rustConstant("    pub const X: usize = 1_000 * 3 * 2;", "X")).toBe(6000);
  expect(() => rustConstant("pub const X: usize = 2 + 2;", "X")).toThrow(new Error("no constant X"));
});

test("reads the visual corpus with visual-cli's limits and the visual library's", () => {
  const cli = repositoryText("crates/visual-cli/src/cli.rs");
  const visualCase = repositoryText("crates/visual-cli/src/case.rs");
  expect(MAX_VISUAL_REFERENCES_BYTES).toBe(rustConstant(cli, "MAX_REFERENCES_BYTES"));
  expect(MAX_VISUAL_CASE_BYTES).toBe(rustConstant(visualCase, "MAX_CASE_BYTES"));
  expect(MAX_IMAGES).toBe(rustConstant(visualCase, "MAX_IMAGES"));
  expect(MAX_RENDERED_PIXELS).toBe(rustConstant(visualCase, "MAX_RENDERED_PIXELS"));
  expect(MAX_IMAGES_PER_SECOND).toBe(rustConstant(repositoryText("crates/visual-core/src/rate.rs"), "MAX_PER_SECOND"));
  expect(MAX_IMAGE_SIDE).toBe(rustConstant(repositoryText("crates/visual-core/src/image.rs"), "MAX_SIDE"));
  expect(MAX_IMAGE_PIXELS).toBe(rustConstant(repositoryText("crates/visual-core/src/image.rs"), "MAX_PIXELS"));
  expect(FULL_SIDE).toBe(rustConstant(repositoryText("crates/visual-boxes/src/square.rs"), "FULL_SIDE"));
});

test("reads a Rust constant written as a product or a power of two, and refuses one it cannot find", () => {
  expect(rustConstant("pub const A: usize = 64 * 1024;", "A")).toBe(65_536);
  expect(rustConstant("    pub const B: u64 = 1 << 28;", "B")).toBe(268_435_456);
  expect(rustConstant("pub const C: u32 = 10_000;", "C")).toBe(10_000);
  expect(() => rustConstant("pub const D: i32 = 1;", "D")).toThrow(new Error("no constant D"));
});
