// The frame both judges print their verdicts in, the audio judge's (`oracle.ts`) and the
// visual judge's (`visual-oracle.ts`): one `ok` line per render that passes, one `FAIL` line
// per problem, each naming its remedy, and one line for a corpus that holds no case. Kept in
// one module, so that the two verdicts cannot drift apart in form.

import { MAX_LINE_CHARS, oneLine } from "@poyetik/config/one-line";

/** What a judge found: one line per render or problem, and the number of problems. */
export interface Verdict {
  /** What to print on stdout, in order: one line per render that passes, or per problem. */
  readonly lines: readonly string[];
  /** Number of problems found: 0 when every case passes, the exit code then being 0. */
  readonly failures: number;
}

/** How a line of a problem opens, padded to the width of {@link PASSED}, so that names align. */
const FAILED = "FAIL     ";

/** How a line of a render that passes opens. */
const PASSED = "ok       ";

/**
 * The problem of a corpus that holds no case: a verdict over nothing proves nothing, so that it
 * is a failure, never a pass.
 */
export const NO_CASE = "the corpus has no case";

/**
 * Whether `value` is a SHA-256 hash as both references files hold one, the one form they are
 * written in: 64 lower-case hexadecimal digits.
 */
export function isSha256(value: unknown): value is string {
  return typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
}

/**
 * The remedy of a value or a hash that differs from what the case and its reference say: a
 * defect of `what` (the audio engine, the visual renderer) or of the oracle, to be fixed; never
 * the reference rewritten to match it, which would hide the defect.
 */
export function notBlessed(what: "engine" | "renderer"): string {
  return `a defect of the ${what} or of the oracle: fix it, never bless the reference to hide it`;
}

/** The lines of a verdict, gathered in the order the judge finds them. */
export class Lines {
  /** The lines so far. */
  readonly #lines: string[] = [];

  /** The problems so far. */
  #failures = 0;

  /**
   * Adds the line of a problem: what it is about (a case, a render, a file), the problem, then
   * its remedy, which names the command to run where there is one, in the form of every hint. Made
   * safe as `oneLine` makes it, the problem bounded before the remedy is added, so that a long
   * problem (a quoted name, a parser's excerpt) is cut and the remedy kept whole: the line then
   * fits {@link MAX_LINE_CHARS}, which a command-line tool's own `oneLine` leaves as it is.
   */
  fail(subject: string, problem: string, remedy: string): void {
    const remedied = oneLine(`: ${remedy}`);
    // In code points, as `oneLine` counts them: its escapes are ASCII.
    this.#lines.push(`${oneLine(`${FAILED}${subject}: ${problem}`, MAX_LINE_CHARS - Array.from(remedied).length)}${remedied}`);
    this.#failures += 1;
  }

  /** Adds the line of a render that passes: what it is (a case, a render), then what was found. */
  ok(subject: string, found: string): void {
    this.#lines.push(`${PASSED}${subject} ${found}`);
  }

  /**
   * The verdict: the lines gathered, or, when there is none, the one problem of a corpus that
   * holds no case ({@link NO_CASE}), with `remedy`, since a judge adds at least one line per
   * case.
   */
  verdict(remedy: string): Verdict {
    if (this.#lines.length === 0) {
      return { lines: [`${FAILED}${NO_CASE}: ${remedy}`], failures: 1 };
    }
    return { lines: [...this.#lines], failures: this.#failures };
  }

  /**
   * The verdict of a judge whose reader refuses a corpus that names no case (the visual
   * oracle's `parseImageReferences`), so that it adds at least one line: the lines gathered.
   * @throws {Error} when there is no line, which that reader makes impossible: a judge that
   * can find no case calls {@link Lines.verdict} with its remedy instead.
   */
  judged(): Verdict {
    if (this.#lines.length === 0) {
      throw new Error("a judge whose corpus cannot be empty found no case");
    }
    return { lines: [...this.#lines], failures: this.#failures };
  }
}
