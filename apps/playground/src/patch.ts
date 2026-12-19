import { PROTECTED_OUTPUT, type ProtectedOutput } from "@poyetik/audio-wasm/web";
/**
 * The frequency of the oscillator of `patch` (a parsed patch), in hertz: the `frequency`
 * parameter of its first `osc~` box that gives a numeric one (an `osc~` box keeping its
 * default frequency, or giving another kind of value, is passed over).
 * @throws {RangeError} when no `osc~` box of `patch` gives a numeric frequency.
 */
export function oscillatorFrequency(patch: unknown): number {
  const nodes: unknown = typeof patch === "object" && patch !== null ? Reflect.get(patch, "nodes") : undefined;
  const frequency = Array.isArray(nodes) ? firstFrequency(nodes) : undefined;
  if (frequency === undefined) {
    throw new RangeError("the patch has no osc~ box with a numeric frequency");
  }
  return frequency;
}

/** The numeric `frequency` parameter of the first `osc~` box of `nodes`, or undefined when none gives one. */
function firstFrequency(nodes: readonly unknown[]): number | undefined {
  for (const node of nodes) {
    if (typeof node === "object" && node !== null && Reflect.get(node, "box") === "osc~") {
      const params: unknown = Reflect.get(node, "params");
      const frequency: unknown = typeof params === "object" && params !== null ? Reflect.get(params, "frequency") : undefined;
      if (typeof frequency === "number") {
        return frequency;
      }
    }
  }
  return undefined;
}

/**
 * The output stage the playground plays through: protected (decision 12), since a page must
 * never blast a listener's ears; the page says so, with its ceiling.
 */
export const PLAYED_OUTPUT: ProtectedOutput = PROTECTED_OUTPUT;
