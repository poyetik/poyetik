// The frequency of the played sine, for the tests: stated by the conformance expectations,
// read by the oracle's own checked reader, apart from any reader of the patch (the page reads
// no patch: the engine plays it).
import { readFileSync } from "node:fs";
import { parseExpectations } from "@poyetik/oracle/inputs";
import { findUp } from "./repository.ts";

/**
 * The frequency of the first channel of the corpus's `sine-440` case, in hertz, as
 * `conformance/expectations.json` states the ideal sine of its render: what the page's
 * readout must measure of the patch it plays.
 * @throws {Error} when the oracle refuses the expectations, or they give that channel no sine.
 */
export function expectedSineFrequency(): number {
  const channel = parseExpectations(JSON.parse(readFileSync(findUp("conformance/expectations.json"), "utf8"))).get("sine-440")?.channels[0];
  if (channel === undefined || !("sine" in channel)) {
    throw new Error("conformance/expectations.json gives sine-440 no sine on its first channel");
  }
  return channel.sine.frequency;
}
