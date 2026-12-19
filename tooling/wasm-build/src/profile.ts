// Where a module's instructions go: the count of each of its functions, measured by
// instrumenting that function alone (`instrument`'s `only`) and running the same work once
// per function. The counts sum to the count of the whole module, which the profile checks,
// so that a cost the benchmarks see is explained function by function the day it appears
// (spec/benchmarks.md).
import { definedFunctions, functionNames, instrument } from "./instrument.ts";

/**
 * Thrown when the counts of the functions do not sum to the count of the whole module: the
 * work differs from one run to the next, or counting a function alone counts it otherwise
 * than the whole module's run does (`instrument`'s `only`).
 */
export class ProfileError extends Error {
  /**
   * Describes the mismatch.
   * @param message The two sums.
   */
  constructor(message: string) {
    super(message);
    this.name = "ProfileError";
  }
}

/** One function's share of a count. */
export interface FunctionCount {
  /** Its index in the module. */
  readonly index: number;
  /** Its name in the module's name section, as the compiler wrote it; undefined when it has none. */
  readonly name: string | undefined;
  /** The instructions it executed, its own only (none of the functions it calls). */
  readonly instructions: bigint;
}

/** A count and its functions. */
export interface Profile {
  /** The instructions the work executed in the whole module. */
  readonly total: bigint;
  /** The functions that executed any, the most first, then by index. */
  readonly functions: readonly FunctionCount[];
}

/**
 * Profiles `module`: `count` runs the same work on the instrumented module it is given and
 * returns the instructions it executed, once on the module counted whole, then once per
 * function, that function counted alone.
 * @throws {ProfileError} when the functions' counts do not sum to the whole module's, naming
 * both sums: the work, or how it is counted function by function, differs from the whole
 * module's run.
 * @throws {InstrumentError} when the module cannot be instrumented, or its name section is
 * malformed: before any work, the names and the functions read first.
 */
export function profile(module: Uint8Array, count: (instrumented: Uint8Array<ArrayBuffer>) => bigint): Profile {
  const names = functionNames(module);
  const defined = definedFunctions(module);
  const total = count(instrument(module));
  const functions: FunctionCount[] = [];
  let sum = 0n;
  for (let index = 0; index !== defined; index += 1) {
    const instructions = count(instrument(module, index));
    sum += instructions;
    if (instructions !== 0n) {
      functions.push({ index, name: names.get(index), instructions });
    }
  }
  if (sum !== total) {
    throw new ProfileError(`the counts of the functions sum to ${String(sum)} instructions, not the whole module's ${String(total)}: the work, or how it is counted function by function, differs from the whole module's run`);
  }
  // Only the difference's sign matters, which Number keeps for any bigint (a nonzero one is a
  // nonzero number, an infinity past the largest); the sort is stable: ties keep their index order.
  functions.sort((first, second) => Number(second.instructions - first.instructions));
  return { total, functions };
}
