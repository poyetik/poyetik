// The reader of the shared visual test matrix: the file read whole, in any JSON layout, and
// every form its layout does not write refused, each with its exact error.

import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { visualConformance } from "../ts/testing/conformance.ts";
import { MATRIX_KEYS, readVisualMatrix } from "../ts/testing/visual-matrix.ts";

/** The real file's text. */
function real(): string {
  return readFileSync(new URL("test-matrix.json", visualConformance(new URL(import.meta.url))), "utf8");
}

/** A matrix of one value per key, each as the layout writes it, which the fixtures below change one at a time. */
const SMALL = {
  image_rates: [[60, 1]],
  image_sizes: [[2, 3]],
  image_indices: ["18446744073709551615"],
  shutters: [[1, 2]],
  instants: [["79228162514264337593543950335", 4_294_967_295]],
};

/** `SMALL` with `key` set to `value`, as text. */
function changed(key: string, value: unknown): string {
  return JSON.stringify({ ...SMALL, [key]: value });
}

test("reads every key of the shared matrix, exact past 2^53", () => {
  const matrix = readVisualMatrix(real());
  expect([matrix.rates.length, matrix.sizes.length, matrix.indices.length, matrix.shutters.length, matrix.instants.length]).toStrictEqual([7, 6, 6, 4, 5]);
  expect(matrix.indices.at(-1)).toBe(18_446_744_073_709_551_615n);
  expect(matrix.instants.at(1)).toStrictEqual({ numerator: 79_228_162_514_264_337_593_543_950_334n, denominator: 7 });
  expect([matrix.rates.at(1), matrix.sizes.at(-1), matrix.shutters.at(-1)]).toStrictEqual([[24_000, 1001], [16_384, 1], [1, 3]]);
});

test("reads the matrix in any JSON layout, one value per line included", () => {
  const text = real();
  const json: unknown = JSON.parse(text);
  expect(readVisualMatrix(JSON.stringify(json, null, 2))).toStrictEqual(readVisualMatrix(text));
  expect(readVisualMatrix(JSON.stringify(json))).toStrictEqual(readVisualMatrix(text));
});

test("reads the largest values the layout writes", () => {
  expect(readVisualMatrix(JSON.stringify(SMALL))).toStrictEqual({
    rates: [[60, 1]],
    sizes: [[2, 3]],
    indices: [2n ** 64n - 1n],
    shutters: [[1, 2]],
    instants: [{ numerator: 2n ** 96n - 1n, denominator: 2 ** 32 - 1 }],
  });
  expect(readVisualMatrix(changed("image_rates", [[0, 2 ** 32 - 1]])).rates).toStrictEqual([[0, 2 ** 32 - 1]]);
  expect(readVisualMatrix(changed("image_indices", ["0"])).indices).toStrictEqual([0n]);
});

test("refuses a key it does not read and a key missing, naming both sets", () => {
  expect(() => readVisualMatrix(JSON.stringify({ ...SMALL, durations: [] }))).toThrow(
    new Error(`test-matrix.json: keys durations, image_indices, image_rates, image_sizes, instants, shutters, not exactly ${MATRIX_KEYS.join(", ")}`),
  );
  const { shutters, ...missing } = SMALL;
  expect(shutters).toHaveLength(1);
  expect(() => readVisualMatrix(JSON.stringify(missing))).toThrow(
    new Error("test-matrix.json: keys image_indices, image_rates, image_sizes, instants, not exactly image_indices, image_rates, image_sizes, instants, shutters"),
  );
});

test("refuses a file that is not a JSON object", () => {
  for (const text of ["[]", "null", "7", '"matrix"']) {
    expect(() => readVisualMatrix(text), text).toThrow(new Error("test-matrix.json is not a JSON object"));
  }
});

test("refuses a wide integer written otherwise than as a decimal string", () => {
  for (const index of [7, "-1", "+1", "01", "1.5", "1e3", " 1", "0x10", "", "١"]) {
    expect(() => readVisualMatrix(changed("image_indices", [index])), String(index)).toThrow(new Error("test-matrix.json: image_indices[0] is not a decimal string"));
  }
  expect(() => readVisualMatrix(changed("instants", [[1, 7]]))).toThrow(new Error("test-matrix.json: instants[0][0] is not a decimal string"));
});

test("refuses a wide integer past its bound", () => {
  expect(() => readVisualMatrix(changed("image_indices", ["0", "18446744073709551616"]))).toThrow(new Error("test-matrix.json: image_indices[1] is above 18446744073709551615"));
  expect(() => readVisualMatrix(changed("instants", [["79228162514264337593543950336", 1]]))).toThrow(new Error("test-matrix.json: instants[0][0] is above 79228162514264337593543950335"));
});

test("refuses a 32-bit integer written otherwise than as one", () => {
  const where = "test-matrix.json: image_sizes[0][1] is not a 32-bit unsigned integer";
  for (const height of ["3", -1, 1.5, 2 ** 32, Number.NaN, null]) {
    expect(() => readVisualMatrix(changed("image_sizes", [[2, height]])), String(height)).toThrow(new Error(where));
  }
  expect(() => readVisualMatrix(changed("instants", [["1", "7"]]))).toThrow(new Error("test-matrix.json: instants[0][1] is not a 32-bit unsigned integer"));
  expect(() => readVisualMatrix(changed("shutters", [[-1, 2]]))).toThrow(new Error("test-matrix.json: shutters[0][0] is not a 32-bit unsigned integer"));
  expect(() => readVisualMatrix(changed("image_rates", [[60, 2 ** 32]]))).toThrow(new Error("test-matrix.json: image_rates[0][1] is not a 32-bit unsigned integer"));
});

test("refuses a pair of another length and a key that is no list", () => {
  for (const rate of [[60], [60, 1, 1], "60/1", { 0: 60, 1: 1 }]) {
    expect(() => readVisualMatrix(changed("image_rates", [[1, 1], rate])), JSON.stringify(rate)).toThrow(new Error("test-matrix.json: image_rates[1] is not a pair"));
  }
  expect(() => readVisualMatrix(changed("instants", [["1"]]))).toThrow(new Error("test-matrix.json: instants[0] is not a pair"));
  for (const key of MATRIX_KEYS) {
    expect(() => readVisualMatrix(changed(key, {})), key).toThrow(new Error(`test-matrix.json: ${key} is not a list`));
  }
});
