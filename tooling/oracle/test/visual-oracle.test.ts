import { describe, expect, test } from "vitest";
import { ImageHasher, LINEAR_RGBA_F32 } from "../src/image-hash.ts";
import { blessedReferences } from "./fixtures.ts";
import { InputError } from "../src/inputs.ts";
import { expectedRow, placement } from "../src/square.ts";
import { checkImages, judgeVisual, parseImageReferences, type Pieces, type VisualCorpus } from "../src/visual-oracle.ts";
import { parseVisualCase, type VisualCase } from "../src/visual-inputs.ts";

/** The text of a case of `width` × `height` pixels, `images` images from image `first`, at 60 per second. */
function caseText(width: number, height: number, images: number, first: number): string {
  return JSON.stringify({ rate: [60, 1], width, height, first, images, square: { side: 32_768, cycle: [1, 1] } });
}

/** The case `caseText` writes, parsed. */
function parsed(width: number, height: number, images: number, first: number): VisualCase {
  return parseVisualCase(caseText(width, height, images, first), "case");
}

/** The bytes `visual-cli export` writes for `declared` when it renders the square exactly. */
function exported(declared: VisualCase): Uint8Array {
  const rows: Uint8Array[] = [];
  for (let image = 0; image < declared.images; image += 1) {
    const where = placement(declared, declared.first + BigInt(image));
    for (let row = 0; row < declared.height; row += 1) {
      rows.push(expectedRow(where, declared.width, row));
    }
  }
  return Uint8Array.from(rows.flatMap((row) => [...row]));
}

/** The image hash of `bytes`, the images of `declared`. */
function hashOf(declared: VisualCase, bytes: Uint8Array): string {
  const hasher = new ImageHasher({ rate: declared.rate, width: declared.width, height: declared.height, encoding: LINEAR_RGBA_F32 });
  hasher.update(bytes);
  return hasher.digest(BigInt(declared.images));
}

/** `bytes` read in order, as a file of that size; `size` and `extra` say it shrank or grew while read. */
function pieces(bytes: Uint8Array, size = bytes.length, extra = new Uint8Array(0)): Pieces {
  const all = Uint8Array.from([...bytes, ...extra]);
  let at = 0;
  return {
    size,
    read: (into) => {
      const piece = all.subarray(at, at + into.length);
      into.set(piece);
      at += piece.length;
      return piece.length;
    },
  };
}

/** `bytes` with the value at `value` (its index among the 32-bit values) given the bits `bits`. */
function withValue(bytes: Uint8Array, value: number, bits: number): Uint8Array {
  const copy = Uint8Array.from(bytes);
  new DataView(copy.buffer).setUint32(4 * value, bits, true);
  return copy;
}

describe("checkImages", () => {
  const declared = parsed(3, 2, 2, 5);
  const bytes = exported(declared);
  const reference = hashOf(declared, bytes);

  test("passes the exact images, giving their hash", () => {
    expect(checkImages(declared, reference, pieces(bytes))).toStrictEqual({ ok: reference });
  });

  test("names the first value that differs by image, row, column and channel, with both values' bits", () => {
    // Value 4 × 3 × 2 + 4 × 3 + 4 + 2 is image 6 (the second), row 1, column 1, blue.
    const changed = withValue(bytes, 24 + 12 + 4 + 2, 0x3f80_0001);
    const expectedBits = new DataView(bytes.buffer).getUint32(4 * (24 + 12 + 4 + 2), true).toString(16).padStart(8, "0");
    expect(checkImages(declared, reference, pieces(changed))).toStrictEqual({ problem: `image 6, row 1, column 1, blue: 0x3f800001, not 0x${expectedBits}` });
  });

  test.each([
    [0, "red"],
    [1, "green"],
    [2, "blue"],
    [3, "alpha"],
    [9, "green"],
  ])("names value %i of the first row by its channel, %s", (value, channel) => {
    const changed = withValue(bytes, value, 0x7fc0_0000);
    const column = Math.floor(value / 4);
    const expectedBits = new DataView(bytes.buffer).getUint32(4 * value, true).toString(16).padStart(8, "0");
    expect(checkImages(declared, reference, pieces(changed))).toStrictEqual({ problem: `image 5, row 0, column ${String(column)}, ${channel}: 0x7fc00000, not 0x${expectedBits}` });
  });

  test("tells a negative zero from a zero, by its bits", () => {
    // The square of image 5 stands at the left: the last pixel of its first row, column 2, is black.
    expect(new DataView(bytes.buffer).getUint32(4 * 8, true)).toBe(0);
    const changed = withValue(bytes, 8, 0x8000_0000);
    expect(checkImages(declared, reference, pieces(changed))).toStrictEqual({ problem: "image 5, row 0, column 2, red: 0x80000000, not 0x00000000" });
  });

  test("refuses a file of another size before reading it, one byte short or over", () => {
    const short = bytes.subarray(0, bytes.length - 1);
    expect(checkImages(declared, reference, pieces(short))).toStrictEqual({ problem: "191 bytes, not the 192 of 2 image(s) of 3x2" });
    expect(checkImages(declared, reference, pieces(Uint8Array.from([...bytes, 0])))).toStrictEqual({ problem: "193 bytes, not the 192 of 2 image(s) of 3x2" });
  });

  test("refuses a file that shrank or grew while it was read", () => {
    expect(checkImages(declared, reference, pieces(bytes.subarray(0, 100), bytes.length))).toStrictEqual({ problem: "ends inside image 6, row 0: the file shrank while it was read" });
    expect(checkImages(declared, reference, pieces(bytes, bytes.length, new Uint8Array(1)))).toStrictEqual({ problem: "goes on past its images: the file grew while it was read" });
  });

  test("refuses exact images whose hash is not the reference", () => {
    const other = "0".repeat(64);
    expect(checkImages(declared, other, pieces(bytes))).toStrictEqual({ problem: `image hash ${reference}, not the reference ${other}` });
  });
});

describe("parseImageReferences", () => {
  const hash = "a".repeat(64);
  const other = "0123456789abcdef".repeat(4);

  test("reads the references only as visual-cli bless writes them, in the order of their names' UTF-8 bytes", () => {
    expect(parseImageReferences(`{\n  "one": "${hash}",\n  "two": "${other}"\n}\n`)).toStrictEqual(
      new Map([
        ["one", hash],
        ["two", other],
      ]),
    );
    // UTF-8 order: "10" before "9", and a name past the Basic Multilingual Plane after "é".
    expect(parseImageReferences(`{\n  "10": "${hash}",\n  "9": "${hash}"\n}\n`)).toStrictEqual(
      new Map([
        ["10", hash],
        ["9", hash],
      ]),
    );
    expect(parseImageReferences(`{\n  "é": "${hash}",\n  "😀": "${hash}"\n}\n`)).toStrictEqual(
      new Map([
        ["é", hash],
        ["😀", hash],
      ]),
    );
    // A key JavaScript holds specially is a name like another.
    expect([...parseImageReferences(`{\n  "__proto__": "${hash}"\n}\n`).keys()]).toStrictEqual(["__proto__"]);
    expect(blessedReferences({ two: other, one: hash })).toBe(`{\n  "one": "${hash}",\n  "two": "${other}"\n}\n`);
  });

  test.each([
    ["another order", `{\n  "two": "${other}",\n  "one": "${hash}"\n}\n`],
    ["the order of UTF-16 code units", `{\n  "😀": "${hash}",\n  "￿": "${hash}"\n}\n`],
    ["a name written twice", `{\n  "one": "${hash}",\n  "one": "${hash}"\n}\n`],
    ["one line", `{"one": "${hash}"}\n`],
    ["no final newline", `{\n  "one": "${hash}"\n}`],
    ["four spaces in", `{\n    "one": "${hash}"\n}\n`],
    ["a trailing space", `{\n  "one": "${hash}" \n}\n`],
  ])("refuses the references written in %s", (_name, text) => {
    expect(() => parseImageReferences(text)).toThrow(new InputError("references.json is not as visual-cli bless writes it (names sorted, one a line, two spaces in, a final newline)"));
  });

  test.each(["{}\n", "{\n\n}\n", "{}"])("refuses %j, which names no case", (text) => {
    expect(() => parseImageReferences(text)).toThrow(new InputError("references.json names no case"));
  });

  test("refuses a name that is not well-formed Unicode, which JSON writes back unchanged", () => {
    expect(() => parseImageReferences(`{\n  "\\ud800": "${hash}"\n}\n`)).toThrow(new InputError("references.json: a name is not well-formed Unicode"));
  });

  test.each(["null", "[]", "\"a\"", "1"])("refuses %s, which is not an object", (text) => {
    expect(() => parseImageReferences(text)).toThrow(new InputError("references.json is not an object"));
  });

  test.each(["", "{", `\uFEFF{\n  "one": "${hash}"\n}\n`])("refuses %j, which is not JSON (a byte order mark included), naming the parser's reason", (text) => {
    let reason = "parsed";
    try {
      JSON.parse(text);
    } catch (error) {
      reason = String(error);
    }
    expect(() => parseImageReferences(text)).toThrow(new InputError(`references.json is not JSON (${reason})`));
  });

  test.each([`"${"A".repeat(64)}"`, `"${"a".repeat(63)}"`, `"${"a".repeat(65)}"`, `" ${"a".repeat(63)}"`, "1", "null", `["${hash}"]`])("refuses the hash %s", (written) => {
    expect(() => parseImageReferences(`{\n  "one": ${written}\n}\n`)).toThrow(new InputError("references.json: one is not a SHA-256 hash"));
  });
});

describe("judgeVisual", () => {
  const small = parsed(2, 1, 1, 0);
  const smallBytes = exported(small);
  const larger = parsed(3, 2, 2, 5);
  const largerBytes = exported(larger);

  /** A corpus of the given parts, every exported file read from `files`. */
  function corpus(cases: Record<string, string>, references: Record<string, string>, files: Record<string, Uint8Array>): VisualCorpus {
    return {
      cases: new Map(Object.entries(cases)),
      references: blessedReferences(references),
      exported: new Set(Object.keys(files)),
      withImages: (name, check) => {
        const bytes = files[name];
        if (bytes === undefined) {
          throw new Error(`cannot read ${name}.rgba32f: ENOENT`);
        }
        return check(pieces(bytes));
      },
      casesDir: "vis/cases",
      commands: {
        export: "cargo run -p visual-cli -- export /repo/vis /repo/out",
        bless: "cargo run -p visual-cli -- bless /repo/vis",
        read: (path) => `cargo run -p visual-cli -- read /repo/${path}`,
        restore: (path) => `git checkout HEAD -- /repo/${path}`,
      },
    };
  }

  test("passes every case, sorted by name, each with its hash", () => {
    const verdict = judgeVisual(
      corpus({ zeta: caseText(2, 1, 1, 0), alpha: caseText(3, 2, 2, 5) }, { zeta: hashOf(small, smallBytes), alpha: hashOf(larger, largerBytes) }, { zeta: smallBytes, alpha: largerBytes }),
    );
    expect(verdict).toStrictEqual({ lines: [`ok       alpha ${hashOf(larger, largerBytes)}`, `ok       zeta ${hashOf(small, smallBytes)}`], failures: 0 });
  });

  test("judges a corpus of one name, its references never empty", () => {
    expect(judgeVisual({ ...corpus({}, {}, {}), references: blessedReferences({ x: "0".repeat(64) }) }).lines).toStrictEqual([
      "FAIL     x: missing case file, exported images: restore the case file, or remove what names it (see: git checkout HEAD -- /repo/vis/cases/x.json)",
    ]);
  });

  test("names what each case lacks, every lack at once, and goes on with the others", () => {
    const hash = hashOf(small, smallBytes);
    const verdict = judgeVisual(
      corpus(
        { full: caseText(2, 1, 1, 0), "no-file": caseText(2, 1, 1, 0), "no-hash": caseText(2, 1, 1, 0), "only-case": caseText(2, 1, 1, 0) },
        { full: hash, "no-file": hash, "no-case": hash, "only-no-case": hash },
        { full: smallBytes, "no-hash": smallBytes, alone: smallBytes, "only-no-case": smallBytes },
      ),
    );
    expect(verdict).toStrictEqual({
      lines: [
        "FAIL     alone: missing case file, reference hash: restore the case file, or remove what names it (see: git checkout HEAD -- /repo/vis/cases/alone.json)",
        `ok       full ${hash}`,
        "FAIL     no-case: missing case file, exported images: restore the case file, or remove what names it (see: git checkout HEAD -- /repo/vis/cases/no-case.json)",
        "FAIL     no-file: missing exported images: export them (see: cargo run -p visual-cli -- export /repo/vis /repo/out)",
        "FAIL     no-hash: missing reference hash: a new case: review its images, then write its reference (see: cargo run -p visual-cli -- bless /repo/vis)",
        "FAIL     only-case: missing reference hash, exported images: a new case: review its images, then write its reference (see: cargo run -p visual-cli -- bless /repo/vis)",
        "FAIL     only-no-case: missing case file: restore the case file, or remove what names it (see: git checkout HEAD -- /repo/vis/cases/only-no-case.json)",
      ],
      failures: 6,
    });
  });

  test("fails a case that is not valid, naming it, and a file whose images are wrong", () => {
    const hash = hashOf(small, smallBytes);
    const verdict = judgeVisual(corpus({ bad: "{}", wrong: caseText(2, 1, 1, 0) }, { bad: hash, wrong: "0".repeat(64) }, { bad: smallBytes, wrong: smallBytes }));
    expect(verdict.failures).toBe(2);
    expect(verdict.lines).toStrictEqual([
      `FAIL     bad: ${errorOf(() => parseVisualCase("{}", "bad"))} (see: cargo run -p visual-cli -- read /repo/vis/cases/bad.json)`,
      `FAIL     wrong.rgba32f: image hash ${hash}, not the reference ${"0".repeat(64)}: a defect of the renderer or of the oracle: fix it, never bless the reference to hide it`,
    ]);
  });

  test("gives each problem of an exported file its remedy: the export again for its size, a fix for its values", () => {
    const hash = hashOf(small, smallBytes);
    const changed = withValue(smallBytes, 0, 0x7fc0_0000);
    const verdict = judgeVisual(
      corpus(
        { short: caseText(2, 1, 1, 0), value: caseText(2, 1, 1, 0) },
        { short: hash, value: hash },
        { short: smallBytes.subarray(0, 4), value: changed },
      ),
    );
    expect(verdict.lines).toStrictEqual([
      "FAIL     short.rgba32f: 4 bytes, not the 32 of 1 image(s) of 2x1: export the images again (see: cargo run -p visual-cli -- export /repo/vis /repo/out)",
      `FAIL     value.rgba32f: image 0, row 0, column 0, red: 0x7fc00000, not 0x${new DataView(smallBytes.buffer).getUint32(0, true).toString(16).padStart(8, "0")}: a defect of the renderer or of the oracle: fix it, never bless the reference to hide it`,
    ]);
  });

  test("lets an error that is no case's fault through: a file that cannot be read stops the judgement", () => {
    const hash = hashOf(small, smallBytes);
    const unreadable: VisualCorpus = {
      ...corpus({ one: caseText(2, 1, 1, 0) }, { one: hash }, { one: smallBytes }),
      withImages: () => {
        throw new Error("cannot read one.rgba32f: EACCES");
      },
    };
    expect(() => judgeVisual(unreadable)).toThrow(new Error("cannot read one.rgba32f: EACCES"));
    expect(() => judgeVisual({ ...corpus({}, {}, {}), references: "[]" })).toThrow(new InputError("references.json is not an object"));
  });
});

/** The message `action` throws. */
function errorOf(action: () => unknown): string {
  try {
    action();
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
  return "nothing thrown";
}
