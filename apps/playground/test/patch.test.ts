import { loadPatch } from "@poyetik/audio-wasm/web";
import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { oscillatorFrequency } from "../src/patch.ts";
import { SINE_440, sineFrequency } from "../src/sine.ts";
import { findUp } from "./repository.ts";

test("is the sine-440 patch of the conformance corpus, whose render has a reference hash, byte for byte", () => {
  // Compared as numbers: the page's bytes come from jsdom's realm, the file's from Node's.
  expect([...SINE_440]).toStrictEqual([...readFileSync(findUp("conformance/patches/sine-440.json"))]);
});

test("plays a sine of 440 Hz, read from its patch", () => {
  expect(sineFrequency()).toBe(440);
});

test("reads the frequency of the first osc~ box that gives a number, past every other box", () => {
  const osc = (frequency: unknown): unknown => ({ id: 1, box: "osc~", params: { frequency } });
  expect(oscillatorFrequency({ nodes: [{ id: 2, box: "dac~", params: { frequency: 1 } }, osc(0.5)] })).toBe(0.5);
  expect(oscillatorFrequency({ nodes: [null, 3, { box: "osc~" }, { box: "osc~", params: 7 }, { box: "osc~", params: null }, osc("440"), osc(-0)] })).toBe(-0);
  expect(oscillatorFrequency({ nodes: [osc(880), osc(220)] })).toBe(880);
});

test("refuses a patch with no osc~ box giving a numeric frequency", () => {
  const refused = new RangeError("the patch has no osc~ box with a numeric frequency");
  for (const patch of [null, undefined, 440, "osc~", {}, { nodes: {} }, { nodes: [] }, { nodes: [{ box: "osc~", params: { frequency: null } }] }, { nodes: [{ box: "dac~", params: { frequency: 440 } }] }]) {
    expect(() => oscillatorFrequency(patch), JSON.stringify(patch)).toThrow(refused);
  }
});

test("is accepted by the engine, with two channels", async () => {
  const wasm = readFileSync(new URL(import.meta.resolve("@poyetik/audio-wasm/engine.wasm")));
  const loaded = await loadPatch(wasm.buffer.slice(wasm.byteOffset, wasm.byteOffset + wasm.byteLength), SINE_440, 48_000);
  expect(loaded.channels).toBe(2);
});
