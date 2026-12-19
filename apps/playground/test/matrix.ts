// The shared test matrix (conformance/test-matrix.json), read by the playground's tests and its
// Playwright configuration through its one reader, `@poyetik/config`'s, from the folder the
// tests run in: under jsdom, module URLs are not file URLs.
import { pathToFileURL } from "node:url";
import { testMatrix } from "@poyetik/config/matrix";

/** The matrix of the checkout the tests run in. */
const MATRIX = testMatrix(pathToFileURL(`${process.cwd()}/`));

/** Every sample rate of the matrix, in hertz. */
export const SAMPLE_RATES: readonly number[] = MATRIX.sampleRates;

/** Every IANA time zone of the matrix: the browsers of the end-to-end tests run in them. */
export const TIME_ZONES = MATRIX.timeZones;

/** Every locale of the matrix (BCP 47 tags): the browsers of the end-to-end tests run in them. */
export const LOCALES = MATRIX.locales;
