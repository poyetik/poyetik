// The conformance corpus's sine-440 case, whose render has a reference hash: its exact
// bytes, through the alias of vite.config.ts, never a copy retyped here. Only the page's
// entry point and the unit tests import this module: the end-to-end tests, which Node runs
// without Vite, import the page's other modules.
import SINE_440_TEXT from "@corpus/patches/sine-440.json?raw";
import { oscillatorFrequency } from "./patch.ts";

/** The patch the playground plays, a sine on both channels: the corpus file, byte for byte, as UTF-8. */
export const SINE_440 = new TextEncoder().encode(SINE_440_TEXT);

/** The frequency of the sine the playground plays, in hertz, read from its patch. */
export const SINE_FREQUENCY = oscillatorFrequency(JSON.parse(SINE_440_TEXT));
