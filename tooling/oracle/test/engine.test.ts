// The limits the oracle shares with the engine, tied to their source: the Rust constants
// and the corpus README, read as text. A change on either side fails here until the other
// follows.
import { existsSync, readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { MAX_CASE_BYTES, MAX_EXPECTATIONS_BYTES, MAX_REFERENCES_BYTES, MAX_VISUAL_REFERENCES_BYTES, MAX_WAV_BYTES } from "../src/cli.ts";
import { FULL_SIDE, MAX_IMAGE_PIXELS, MAX_IMAGE_SIDE, MAX_IMAGES, MAX_IMAGES_PER_SECOND, MAX_RENDERED_PIXELS, MAX_VISUAL_CASE_BYTES } from "../src/visual-inputs.ts";
import { MAX_RATE, MIN_RATE } from "../src/inputs.ts";

/** A file of the repository, found by walking up: the tests also run from a copy of the package, deeper in the repository. */
function repositoryText(path: string): string {
  for (let directory = new URL("./", import.meta.url); directory.pathname !== "/"; directory = new URL("../", directory)) {
    const candidate = new URL(path, directory);
    if (existsSync(candidate)) {
      return readFileSync(candidate, "utf8");
    }
  }
  throw new Error(`${path} not found`);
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
