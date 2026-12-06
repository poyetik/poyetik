/** An output stage, by its kind. */
export interface Output {
  /** Its kind. */
  readonly kind: string;
}

/** Refused: a caller names `O` and passes no output, typed as an output it was never given. */
export function loaded<O extends Output>(rate: number, output?: O): O | number {
  return output ?? rate;
}

/** Accepted: overloads, `O` named only where a required argument carries it. */
export function stage(rate: number): number;
/** Accepted: the overload that takes the output. */
export function stage<O extends Output>(rate: number, output: O): O;
/** The implementation, which no caller calls, and which the rule does not read: its `O` is no argument's. */
export function stage<O extends Output>(rate: number, output?: O): O | number {
  return output ?? rate;
}
