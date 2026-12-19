import { existsSync, readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { boundedLine, firstUnsafe, MAX_LINE_CHARS, oneLine, shellWord } from "../one-line.ts";

/** Reads a field of a JSON object. */
function field(value: unknown, name: string): unknown {
  return typeof value === "object" && value !== null ? Reflect.get(value, name) : undefined;
}

/** The text a list of `[text, times]` pieces of the vector file stands for. */
function pieces(value: unknown): string {
  if (!Array.isArray(value)) {
    throw new Error("a list of pieces");
  }
  return value
    .map((piece: unknown) => {
      const text: unknown = field(piece, "0");
      const times: unknown = field(piece, "1");
      if (typeof text !== "string" || typeof times !== "number") {
        throw new Error("a piece is [text, times]");
      }
      return text.repeat(times);
    })
    .join("");
}

/** The shared vector file, found by walking up: the tests also run from a copy of the package, deeper in the repository. */
function vectorsFile(): URL {
  for (let directory = new URL("./", import.meta.url); directory.pathname !== "/"; directory = new URL("../", directory)) {
    const candidate = new URL("spec/safe-message-vectors.json", directory);
    if (existsSync(candidate)) {
      return candidate;
    }
  }
  throw new Error("spec/safe-message-vectors.json not found");
}

/** The shared vectors, also read by the tests of `audio_patch::safe_message`. */
const VECTORS: unknown = JSON.parse(readFileSync(vectorsFile(), "utf8"));

test("reproduces the shared vectors of the Rust implementation", () => {
  expect(field(VECTORS, "max_chars")).toBe(1000);
  const vectors = field(VECTORS, "vectors");
  expect(Array.isArray(vectors) && vectors.length).toBe(9);
  for (const vector of Array.isArray(vectors) ? vectors : []) {
    expect(oneLine(pieces(field(vector, "input"))), String(field(vector, "name"))).toBe(pieces(field(vector, "output")));
  }
});

test("bounds a line to the documented length", () => {
  expect(MAX_LINE_CHARS).toBe(1000);
});

test("bounds a line to a smaller length when given one, the mark and whole escapes counted in it", () => {
  // At the bound, kept whole; one past it, cut to the bound with its mark.
  expect([oneLine("abcde", 5), oneLine("abcdef", 5)]).toStrictEqual(["abcde", "abcd…"]);
  // An escape (`\u{a}`, 5 characters) never split: it fits or goes whole.
  expect([oneLine("ab\ncd", 7), oneLine("ab\ncd", 6), oneLine("ab\nc", 8)]).toStrictEqual(["ab…", "ab…", "ab\\u{a}c"]);
  // A bound no character fits leaves the mark alone.
  expect([oneLine("abc", 1), oneLine("a", 1)]).toStrictEqual(["…", "a"]);
});

test("finds the first character a line must not hold", () => {
  expect(firstUnsafe("plain é 音 𝄞  ")).toBeUndefined();
  expect(firstUnsafe("")).toBeUndefined();
  expect(firstUnsafe("a‮b\u001bc")).toBe("‮");
  expect(firstUnsafe("title\n")).toBe("\n");
  // Every range, at both ends, and the neighbors outside.
  for (const character of ["\u0000", "\u001f", "\u007f", "\u009f", "؜", "‎", "‏", " ", " ", "‪", "‮", "⁦", "⁩"]) {
    expect(firstUnsafe(`x${character}`)).toBe(character);
  }
  for (const character of [" ", "~", " ", "؛", "؝", "‍", "‐", "‧", " ", "⁥", "⁪"]) {
    expect(firstUnsafe(character)).toBeUndefined();
  }
});

test.each([
  ["/a/b-c_d.e", "/a/b-c_d.e"],
  ["/a b", "'/a b'"],
  ["/it's", "'/it'\\''s'"],
  ["/a$b", "'/a$b'"],
  ['/a "b"', `'/a "b"'`],
  ["/a`id`", "'/a`id`'"],
  ["/a\\b", "'/a\\b'"],
  ["/x!!", "'/x!!'"],
  ["/é", "'/é'"],
])("writes the path %j as one word of a shell, quoted when it holds more than [A-Za-z0-9_./-]", (path, word) => {
  expect(shellWord(path)).toBe(word);
});

test("writes a relative path as the absolute one it names from where the process runs", () => {
  expect(shellWord("rel")).toBe(`${process.cwd()}/rel`);
});

test("refuses a bound that is not a positive integer, which no line could keep", () => {
  for (const max of [0, -1, Number.NaN, 1.5, Number.POSITIVE_INFINITY, -0]) {
    expect(() => oneLine("abc", max), String(max)).toThrow(new RangeError(`oneLine: a bound of ${String(max)} characters, not a positive integer`));
  }
  // Its edges and one past the documented length are kept.
  expect([oneLine("ab", 1), oneLine("x".repeat(MAX_LINE_CHARS + 1), MAX_LINE_CHARS + 1)]).toStrictEqual(["…", "x".repeat(MAX_LINE_CHARS + 1)]);
});

/** The length of `line` in characters (code points), as `MAX_LINE_CHARS` counts them. */
function chars(line: string): number {
  return Array.from(line).length;
}

test("bounds the whole printed line, its prefix and its remedy included, at MAX_LINE_CHARS", () => {
  const remedy = " (see: pnpm -w roadmap help)";
  const room = MAX_LINE_CHARS - "error: ".length - remedy.length;
  // At the limit, the reason is kept whole; one character past it, it is cut to its mark.
  expect(boundedLine("error: ", "x".repeat(room), remedy)).toBe(`error: ${"x".repeat(room)}${remedy}`);
  expect(boundedLine("error: ", "x".repeat(room + 1), remedy)).toBe(`error: ${"x".repeat(room - 1)}…${remedy}`);
  expect(chars(boundedLine("error: ", "é".repeat(3 * MAX_LINE_CHARS), remedy))).toBe(MAX_LINE_CHARS);
  // An escape counts whole, as `oneLine` counts it, and no remedy means none.
  expect([boundedLine("error: ", "a\nb"), boundedLine("error: ", "a\nb", "")]).toStrictEqual(["error: a\\u{a}b", "error: a\\u{a}b"]);
  // Escapes of 5 characters: 198 of them and the mark fit the 993 left after "error: " (991).
  expect(boundedLine("error: ", "\n".repeat(MAX_LINE_CHARS))).toBe(`error: ${"\\u{a}".repeat(198)}…`);
});

test("keeps a remedy whole that leaves no room for the reason, which is cut to its mark", () => {
  const remedy = ` (see: ${"p".repeat(MAX_LINE_CHARS)})`;
  expect(boundedLine("error: ", "the reason", remedy)).toBe(`error: …${remedy}`);
  expect(boundedLine("error: ", "", remedy)).toBe(`error: ${remedy}`);
});
