// The frequency of the played sine, for the tests: stated by the conformance expectations,
// apart from any reader of the patch (the engine is the patch format's only reader).
import { readFileSync } from "node:fs";
import { findUp } from "./repository.ts";

/**
 * The frequency of the first channel of the corpus's `sine-440` case, in hertz, as
 * `conformance/expectations.json` states the ideal sine of its render: what the page's
 * readout must measure of the patch it plays.
 * @throws {Error} when the expectations give that channel no numeric sine frequency.
 */
export function expectedSineFrequency(): number {
  const all: unknown = JSON.parse(readFileSync(findUp("conformance/expectations.json"), "utf8"));
  const sine: unknown = ["sine-440", "channels", 0, "sine", "frequency"].reduce<unknown>((value, key) => (typeof value === "object" && value !== null ? Reflect.get(value, key) : undefined), all);
  if (typeof sine !== "number") {
    throw new Error("conformance/expectations.json gives sine-440 no numeric frequency on its first channel");
  }
  return sine;
}
