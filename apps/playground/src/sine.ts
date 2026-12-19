// The conformance corpus's sine-440 patch: its exact bytes, through the alias of
// vite.config.ts, never a copy retyped here. The corpus holds a reference hash of its
// render at 48 kHz without the protected output stage; the page plays it otherwise (through
// that stage, at the device's rate), a render no hash holds. Only the page's
// entry point and the unit tests import this module: the end-to-end tests, which Node runs
// without Vite, import the page's other modules.
import SINE_440_TEXT from "@corpus/patches/sine-440.json?raw";
import { oscillatorFrequency } from "./patch.ts";

/** The patch the playground plays, a sine on both channels: the corpus file, byte for byte, as UTF-8. */
export const SINE_440 = new TextEncoder().encode(SINE_440_TEXT);

/**
 * The frequency of the sine the playground plays, in hertz, read from its patch when asked:
 * never while the module loads, so that a mutant of the patch's reader fails the tests that
 * ask for it rather than every import of this module.
 * @throws {RangeError} when its patch gives no oscillator a numeric frequency (`oscillatorFrequency`).
 */
export function sineFrequency(): number {
  return oscillatorFrequency(JSON.parse(SINE_440_TEXT));
}
