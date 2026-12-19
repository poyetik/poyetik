import { expect, test, vi } from "vitest";
import { SampleHistory } from "../src/history.ts";

test("starts empty", () => {
  expect(new SampleHistory(4).snapshot()).toStrictEqual(new Float32Array());
});

test("keeps samples in order until full", () => {
  const history = new SampleHistory(4);
  history.push(new Float32Array([1, 2]));
  expect(history.snapshot()).toStrictEqual(new Float32Array([1, 2]));
  history.push(new Float32Array([3]));
  expect(history.snapshot()).toStrictEqual(new Float32Array([1, 2, 3]));
});

test("drops the oldest samples once full", () => {
  const history = new SampleHistory(4);
  history.push(new Float32Array([1, 2, 3]));
  history.push(new Float32Array([4, 5, 6]));
  expect(history.snapshot()).toStrictEqual(new Float32Array([3, 4, 5, 6]));
  history.push(new Float32Array([7]));
  expect(history.snapshot()).toStrictEqual(new Float32Array([4, 5, 6, 7]));
});

test("keeps only the end of a render quantum larger than the history", () => {
  const history = new SampleHistory(3);
  history.push(new Float32Array([9]));
  history.push(new Float32Array([1, 2, 3, 4, 5]));
  expect(history.snapshot()).toStrictEqual(new Float32Array([3, 4, 5]));
  history.push(new Float32Array([6, 7, 8]));
  expect(history.snapshot()).toStrictEqual(new Float32Array([6, 7, 8]));
});

test("ignores empty render quanta", () => {
  const history = new SampleHistory(2);
  history.push(new Float32Array([1]));
  history.push(new Float32Array());
  expect(history.snapshot()).toStrictEqual(new Float32Array([1]));
});

test("refuses a size that is not a whole number of samples from 1, and keeps one sample at 1", () => {
  for (const size of [0, -0, -1, 0.5, 1.5, Number.NaN, Number.POSITIVE_INFINITY, 2 ** 53]) {
    expect(() => new SampleHistory(size), String(size)).toThrow(new RangeError(`a history keeps a whole number of samples from 1, not ${String(size)}`));
  }
  const history = new SampleHistory(1);
  history.push(new Float32Array([1, 2]));
  history.push(new Float32Array([3]));
  expect(history.snapshot()).toStrictEqual(new Float32Array([3]));
});

test("makes no view of the samples it is given: nothing allocated per render quantum", () => {
  const history = new SampleHistory(4);
  const views = vi.spyOn(Float32Array.prototype, "subarray");
  history.push(new Float32Array([1, 2, 3, 4, 5, 6]));
  history.push(new Float32Array([7]));
  expect(views).not.toHaveBeenCalled();
  views.mockRestore();
  expect(history.snapshot()).toStrictEqual(new Float32Array([4, 5, 6, 7]));
});
