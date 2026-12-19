import { PROTECTED_OUTPUT, type ProtectedOutput } from "@poyetik/audio-wasm/web";
/**
 * The output stage the playground plays through: protected (decision 12), since a page must
 * never blast a listener's ears; the page says so, with its ceiling.
 */
export const PLAYED_OUTPUT: ProtectedOutput = PROTECTED_OUTPUT;
