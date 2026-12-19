import { loadPatch } from "@poyetik/audio-wasm/web";
import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { SINE_440 } from "../src/sine.ts";
import { findUp } from "./repository.ts";
import { expectedSineFrequency } from "./sine-frequency.ts";

test("is the sine-440 patch of the conformance corpus, byte for byte", () => {
  // Compared as numbers: the page's bytes come from jsdom's realm, the file's from Node's.
  expect([...SINE_440]).toStrictEqual([...readFileSync(findUp("conformance/patches/sine-440.json"))]);
});

test("plays a sine of 440 Hz, as the conformance expectations state it apart from any reader of the patch", () => {
  expect(expectedSineFrequency()).toBe(440);
});

test("is accepted by the engine, with two channels", async () => {
  const wasm = readFileSync(new URL(import.meta.resolve("@poyetik/audio-wasm/engine.wasm")));
  const loaded = await loadPatch(wasm.buffer.slice(wasm.byteOffset, wasm.byteOffset + wasm.byteLength), SINE_440, 48_000);
  expect(loaded.channels).toBe(2);
});
