import { MAX_LINE_CHARS } from "@poyetik/config/one-line";
import { expect, test } from "vitest";
import { isSha256, Lines, NO_CASE, notBlessed } from "../src/verdict.ts";

test("prints a problem as its subject, the problem and its remedy, and counts it", () => {
  const lines = new Lines();
  lines.fail("sine binary32", "missing WAV file", "export it (see: cargo run -p audio-cli -- export a b)");
  lines.ok("sine binary64", "ab12 (1 channel(s))");
  lines.fail("cube", "missing case file", "restore it (see: git checkout HEAD -- :/c)");
  expect(lines.verdict("never used")).toStrictEqual({
    lines: [
      "FAIL     sine binary32: missing WAV file: export it (see: cargo run -p audio-cli -- export a b)",
      "ok       sine binary64 ab12 (1 channel(s))",
      "FAIL     cube: missing case file: restore it (see: git checkout HEAD -- :/c)",
    ],
    failures: 2,
  });
});

test("cuts a long problem before its remedy, which it keeps whole, the line within the bound", () => {
  const remedy = "export it (see: cargo run -p audio-cli -- export a b)";
  const lines = new Lines();
  lines.fail("case", "x".repeat(2 * MAX_LINE_CHARS), remedy);
  // What fits beside the remedy, the mark included, then the remedy whole.
  const kept = MAX_LINE_CHARS - `: ${remedy}`.length - "FAIL     case: ".length - 1;
  lines.fail("line\nbreak", "a\u001b[31m", remedy);
  expect(lines.verdict("never used").lines).toStrictEqual([`FAIL     case: ${"x".repeat(kept)}…: ${remedy}`, `FAIL     line\\u{a}break: a\\u{1b}[31m: ${remedy}`]);
  expect(Array.from(lines.verdict("never used").lines[0] ?? "")).toHaveLength(MAX_LINE_CHARS);
});

test("passes a verdict of ok lines alone with no failure", () => {
  const lines = new Lines();
  lines.ok("sine binary64", "ab12");
  expect(lines.verdict("never used")).toStrictEqual({ lines: ["ok       sine binary64 ab12"], failures: 0 });
});

test("fails a verdict with no line at all as a corpus holding no case, with its remedy", () => {
  expect(NO_CASE).toBe("the corpus has no case");
  expect(new Lines().verdict("restore it (see: git checkout HEAD -- :/conformance)")).toStrictEqual({
    lines: ["FAIL     the corpus has no case: restore it (see: git checkout HEAD -- :/conformance)"],
    failures: 1,
  });
});

test("hands out a copy of its lines, which a later line does not change", () => {
  const lines = new Lines();
  lines.ok("a", "1");
  const first = lines.verdict("never used");
  const judged = lines.judged();
  lines.ok("b", "2");
  expect(first.lines).toStrictEqual(["ok       a 1"]);
  expect(judged.lines).toStrictEqual(["ok       a 1"]);
});

test("gives a judge whose corpus cannot be empty its lines, and refuses it a verdict with none", () => {
  const lines = new Lines();
  expect(() => lines.judged()).toThrow(new Error("a judge whose corpus cannot be empty found no case"));
  lines.fail("one", "wrong", "fix it");
  lines.ok("two", "ab12");
  expect(lines.judged()).toStrictEqual({ lines: ["FAIL     one: wrong: fix it", "ok       two ab12"], failures: 1 });
});

test("names the defect of the engine or of the renderer, never a bless", () => {
  expect([notBlessed("engine"), notBlessed("renderer")]).toStrictEqual([
    "a defect of the engine or of the oracle: fix it, never bless the reference to hide it",
    "a defect of the renderer or of the oracle: fix it, never bless the reference to hide it",
  ]);
});

test("reads a SHA-256 hash only as 64 lower-case hexadecimal digits", () => {
  const hash = "0123456789abcdef".repeat(4);
  const refused = [hash.slice(1), `${hash}0`, hash.toUpperCase(), `${hash.slice(1)}g`, ` ${hash.slice(1)}`, `${hash}\n`, `\n${hash}`, "", 0, null, [hash]];
  expect([isSha256(hash), refused.filter((value) => isSha256(value))]).toStrictEqual([true, []]);
});
