// What every command-line tool of the repository does to untrusted text before printing
// it: the same characters and the same bound as `audio_patch::safe_message` in Rust,
// checked on the shared vectors of spec/safe-message-vectors.json; and how a path is
// written in a hint, as one word of a shell.
import { resolve } from "node:path";

/**
 * Longest line a command-line tool prints, in characters (code points) after escaping: the
 * whole printed line, its prefix and its remedy included ({@link boundedLine}), and the
 * longest text {@link oneLine} returns by default.
 */
export const MAX_LINE_CHARS = 1000;

/**
 * The ranges of code points that must not reach a terminal as they are, both ends
 * included: the control characters (C0, DEL and C1: a newline forges a second line, ESC
 * starts terminal sequences), the bidirectional formatting characters (they reorder what
 * is shown) and the Unicode line and paragraph separators.
 */
const UNSAFE: readonly (readonly [number, number])[] = [
  [0x00, 0x1f],
  [0x7f, 0x9f],
  [0x61c, 0x61c],
  [0x200e, 0x200f],
  [0x2028, 0x2029],
  [0x202a, 0x202e],
  [0x2066, 0x2069],
];

/** The code point of `character`, a string of one code point. */
function codeOf(character: string): number {
  // `codePointAt(0)` is undefined only for an empty string, which a character never is.
  return Number(character.codePointAt(0));
}

/** Whether `character` (one code point) is one {@link oneLine} escapes. */
function isUnsafe(character: string): boolean {
  const code = codeOf(character);
  return UNSAFE.some(([first, last]) => code >= first && code <= last);
}

/**
 * The first character of `text` that could break a line or drive a terminal (see
 * {@link oneLine}), or `undefined` when there is none: for the readers that refuse such
 * text instead of escaping it.
 */
export function firstUnsafe(text: string): string | undefined {
  for (const character of text) {
    if (isUnsafe(character)) {
      return character;
    }
  }
  return undefined;
}

/**
 * `text` made safe to print as one line, and bounded: every character that could break
 * the line or drive a terminal is escaped as `\u{..}` (lowercase hexadecimal, as Rust's
 * `char::escape_unicode` writes it); past `max` characters, {@link MAX_LINE_CHARS} unless
 * given (an escape counted whole, never split), the text is cut and marked with `…`, which
 * counts in `max`. A smaller `max` bounds a reason before a prefix or a remedy is added to
 * it ({@link boundedLine}, which every tool's line quoting text goes through).
 * @throws {RangeError} when `max` is not a positive integer: no line keeps a bound of 0 or
 * less, since the mark alone takes one character, and NaN or a fraction is no count.
 */
export function oneLine(text: string, max: number = MAX_LINE_CHARS): string {
  if (!Number.isInteger(max) || max < 1) {
    throw new RangeError(`oneLine: a bound of ${String(max)} characters, not a positive integer`);
  }
  let safe = "";
  // Where to cut if the text is too long: after the last whole character (or escape)
  // that leaves room for the `…`.
  let cut = 0;
  let used = 0;
  for (const character of text) {
    // An escape is ASCII: its length is its count of characters; any other piece is one
    // character, of one or two UTF-16 units.
    const escaped = isUnsafe(character);
    const piece = escaped ? `\\u{${codeOf(character).toString(16)}}` : character;
    used += escaped ? piece.length : 1;
    if (used > max) {
      return `${safe.slice(0, cut)}…`;
    }
    safe += piece;
    if (used < max) {
      cut = safe.length;
    }
  }
  return safe;
}

/**
 * The printed line `prefix`, `reason`, `remedy`, bounded as a whole: at most
 * {@link MAX_LINE_CHARS} characters (code points), `reason` made one line by {@link oneLine}
 * and cut to the room `prefix` and `remedy` leave, so that every tool's line keeps one
 * bound. `prefix` (such as `error: `) and `remedy` (a hint naming the command to run) are the
 * tool's own text, kept whole: a cut command no longer runs. A remedy that leaves no room
 * for the reason keeps its line past the bound, the reason cut to its mark. A line without
 * a remedy passes `""`, never nothing, so that a remedy computed as nothing shows in it.
 */
export function boundedLine(prefix: string, reason: string, remedy: string): string {
  const room = MAX_LINE_CHARS - Array.from(prefix).length - Array.from(remedy).length;
  return `${prefix}${oneLine(reason, Math.max(1, room))}${remedy}`;
}

/**
 * `path` from the root of the file system, as one word of a shell, so that a hint naming it
 * runs from any directory: as it is when it holds only letters, digits and `_./-`, else
 * between single quotes, each quote of it written `'\''`. Single quotes, never double: in
 * double quotes, an interactive shell (bash, zsh) expands history on `!`, which no escape
 * there stops in both, and reads `$`, a backquote and `\`; between single quotes it reads
 * nothing. A character {@link oneLine} escapes stays in the word: a caller that prints it
 * checks it first ({@link firstUnsafe}).
 */
export function shellWord(path: string): string {
  const absolute = resolve(path);
  return /^[A-Za-z0-9_./-]+$/u.test(absolute) ? absolute : `'${absolute.replaceAll("'", "'\\''")}'`;
}
