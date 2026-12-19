// The shared test matrix (conformance/test-matrix.json), read by the roadmap's tests and its
// Playwright configuration through its one reader, `@poyetik/config`'s: the time zones and
// locales are never retyped.
import { testMatrix } from "@poyetik/config/matrix";

/** The matrix of the checkout holding this file. */
const MATRIX = testMatrix(new URL(import.meta.url));

/** Every IANA time zone of the matrix. */
export const TIME_ZONES = MATRIX.timeZones;

/** Every locale of the matrix (BCP 47 tags). */
export const LOCALES = MATRIX.locales;

/**
 * The offset `Date#getTimezoneOffset` gives in `timeZone` at the instant `time` (minutes behind UTC;
 * 2026-01-05 by default), computed by `Intl` independently of `TZ`: a test asserts it to prove that
 * its zone really took effect.
 */
export function offsetOf(timeZone: string, time: number = Date.UTC(2026, 0, 5, 12)): number {
  const name = new Intl.DateTimeFormat("en-US", { timeZone, timeZoneName: "longOffset" })
    .formatToParts(time)
    .find((part) => part.type === "timeZoneName")?.value;
  const match = /^GMT(?:([+-])(\d{2}):(\d{2}))?$/.exec(name ?? "");
  if (match === null) {
    throw new Error(`unknown offset for ${timeZone}: ${String(name)}`);
  }
  const [, sign, hours = "0", minutes = "0"] = match;
  const total = Number(hours) * 60 + Number(minutes);
  // East of UTC is a negative offset; `0 - total` keeps UTC at +0, as `getTimezoneOffset` gives it.
  return sign === "+" ? 0 - total : total;
}
