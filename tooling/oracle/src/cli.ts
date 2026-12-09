/** The `oracle` command, with its file access injected. */

import { join, resolve } from "node:path";
import { oneLine } from "@poyetik/config/one-line";
import { judge } from "./oracle.ts";
import { settlingVectors } from "./settling.ts";
import type { Verdict } from "./verdict.ts";
import { IMAGES_EXTENSION, judgeVisual, type Pieces } from "./visual-oracle.ts";
import { MAX_VISUAL_CASE_BYTES } from "./visual-inputs.ts";

/** Usage of the command, printed on stdout by `node src/bin.ts help`, run in tooling/oracle. */
export const USAGE =
  "usage: node src/bin.ts <conformance dir> <dir of exported WAV files>\n       node src/bin.ts visual <visual conformance dir> <dir of exported images>\n       node src/bin.ts settling-vectors <test matrix>\n       node src/bin.ts help\n(in tooling/oracle)";

/** Largest test matrix, in bytes: 64 KiB, far above `conformance/test-matrix.json`. */
export const MAX_MATRIX_BYTES = 64 * 1024;

/** Largest visual `references.json`, in bytes: 1 MiB, as `visual-cli` reads it (`MAX_REFERENCES_BYTES`). */
export const MAX_VISUAL_REFERENCES_BYTES = 1024 * 1024;

/** Largest case file, in bytes: 64 KiB, as `audio-cli` reads it (`MAX_CASE_BYTES`). */
export const MAX_CASE_BYTES = 64 * 1024;

/** Largest `references.json`, in bytes: 1 MiB, as `audio-cli` reads it (`MAX_REFERENCES_BYTES`). */
export const MAX_REFERENCES_BYTES = 1024 * 1024;

/** Largest `expectations.json`, in bytes: 1 MiB, the limit of `references.json`, which lists the same cases. */
export const MAX_EXPECTATIONS_BYTES = 1024 * 1024;

/**
 * Largest WAV file, in bytes: what a RIFF header can declare, its 32-bit size field
 * (2^32 − 1) plus the 8 bytes of the `RIFF` tag and that field; a larger file cannot be a
 * valid WAV file.
 */
export const MAX_WAV_BYTES = 2 ** 32 + 7;

/** What the command needs from the outside world. */
export interface Io {
  /**
   * The bytes of the regular file at `path`, of at most `limit` bytes, reading no more
   * than one byte past it; throws when it cannot be read or is larger (the message names it).
   */
  readonly readBytes: (path: string, limit: number) => Uint8Array;
  /**
   * Runs `use` on the regular file at `path`, open from its start and closed after `use`;
   * throws when it cannot be opened, is not a regular file or cannot be read (the message
   * names it).
   */
  readonly withFile: <T>(path: string, use: (file: Pieces) => T) => T;
  /** The names of the entries of the directory `dir`, in any order; throws when it cannot be listed. */
  readonly list: (dir: string) => readonly string[];
  /** Prints one line on stdout: a verdict or the usage. */
  readonly out: (line: string) => void;
  /** Prints one line on stderr: an `error:` line, the only thing the oracle writes there. */
  readonly err: (line: string) => void;
}

/**
 * What a case name may hold, as `audio-cli` reads it (`conformance/README.md`), so that both
 * readers of the corpus accept the same files.
 */
const CASE_NAME = /^[a-z0-9][a-z0-9.-]*$/u;

/**
 * The files an operating system writes into a folder it shows, passed over in a folder of
 * cases: macOS's `.DS_Store` and the files it keeps beside a copied file (`._` then its name), Windows's
 * `Thumbs.db` and `desktop.ini`. The same list as `audio-cli`'s and `visual-cli`'s, which
 * their tests hold to the same names.
 */
const SYSTEM_FILES: ReadonlySet<string> = new Set([".DS_Store", "Thumbs.db", "desktop.ini"]);

/**
 * The case files of `dir`, by name, each read by `read`. Every other file is refused, but
 * those an operating system writes ({@link SYSTEM_FILES}), so that none is skipped in silence.
 * @throws {Error} Naming the first file that is not a `.json` file nor one an operating
 * system writes, or else the first whose name is not a case name.
 */
function caseFiles(io: Io, dir: string, read: (path: string) => string): Map<string, string> {
  const files = new Map<string, string>();
  for (const file of io.list(dir).filter((name) => !SYSTEM_FILES.has(name) && !name.startsWith("._"))) {
    if (!file.endsWith(".json")) {
      throw new Error(`${join(dir, file)}: not a .json file (beside them, a folder of cases or patches may hold only the files operating systems write: .DS_Store, ._*, Thumbs.db and desktop.ini)`);
    }
    files.set(file.slice(0, -".json".length), join(dir, file));
  }
  for (const [name, path] of files) {
    if (!CASE_NAME.test(name)) {
      throw new Error(`${path}: not a case name (lowercase ASCII letters, digits, dots and hyphens, starting with a letter or a digit)`);
    }
  }
  return new Map([...files].map(([name, path]) => [name, read(path)]));
}

/** The files of `dir` with `extension`, by name without it. */
function byName<T>(io: Io, dir: string, extension: string, read: (path: string) => T): Map<string, T> {
  return new Map(
    io
      .list(dir)
      .filter((file) => file.endsWith(extension))
      .map((file) => [file.slice(0, -extension.length), read(join(dir, file))]),
  );
}

/**
 * Reads the text file at `path`, of at most `limit` bytes, as strict UTF-8: a byte that is
 * not UTF-8 is refused, never replaced, as the engine's own reader refuses it.
 * @throws {Error} Naming `path` when the file cannot be read, is larger than `limit` or is
 * not UTF-8, with the decoder's error as its cause.
 */
function readText(io: Io, path: string, limit: number): string {
  const bytes = io.readBytes(path, limit);
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch (error) {
    throw new Error(`${path}: ${String(error)}`, { cause: error });
  }
}

/**
 * Reads the text file at `path`, of at most `limit` bytes, as strict UTF-8, a leading byte order
 * mark kept, for a reader that holds a file to its exact text.
 * @throws {Error} Naming `path` when the file cannot be read, is larger than `limit` or is not
 * UTF-8, with the decoder's error as its cause.
 */
export function readExactText(io: Io, path: string, limit: number): string {
  const bytes = io.readBytes(path, limit);
  try {
    return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch (error) {
    throw new Error(`${path}: ${String(error)}`, { cause: error });
  }
}

/**
 * Reads and parses the JSON file at `path`, of at most `limit` bytes, as strict UTF-8 (see
 * {@link readText}).
 * @throws {Error} Naming `path` when the file cannot be read, is larger than `limit`, or is
 * not UTF-8 or not JSON, with the decoder's or the parser's error as its cause.
 */
export function readJson(io: Io, path: string, limit: number): unknown {
  const text = readText(io, path, limit);
  try {
    return JSON.parse(text);
  } catch (error) {
    throw new Error(`${path}: ${String(error)}`, { cause: error });
  }
}

/**
 * `path` from the root of the file system, as one word of a shell: as it is when it holds only
 * letters, digits and `_./-`, else between single quotes, each quote of it escaped; so that a
 * hint naming it runs from any directory, as visual-cli's hints do.
 */
export function shellWord(path: string): string {
  const absolute = resolve(path);
  return /^[A-Za-z0-9_./-]+$/u.test(absolute) ? absolute : `'${absolute.replaceAll("'", "'\\''")}'`;
}

/** Whether there are exactly two arguments. */
function isPair(args: readonly string[]): args is readonly [string, string] {
  return args.length === 2;
}

/**
 * Runs the oracle, or with `settling-vectors <test matrix>` prints the shared limited-settling
 * vectors for the matrix's rates (`settling.ts`); returns the exit code: 0 when every case
 * passes (or for `help`, or the vectors printed), 1 when a case fails or an input cannot be
 * read, 2 for a usage error. Every error is one
 * `error:` line, naming the file, or for a usage error the reason and where to read the
 * usage. Every verdict and error line is made safe by `oneLine`: what it quotes from the
 * corpus (a case name, a JSON key, a chunk id, the JSON parser's excerpt of a file) can
 * neither drive the terminal nor forge a line, and is bounded.
 */
export function main(args: readonly string[], io: Io): number {
  if (args.length === 1 && args[0] === "help") {
    io.out(USAGE);
    return 0;
  }
  const [mode, ...rest] = args;
  if (mode === "settling-vectors") {
    const [matrix, ...more] = rest;
    if (matrix === undefined || more.length > 0) {
      io.err(`error: settling-vectors expects <test matrix>, got ${String(rest.length)} argument(s) (see: pnpm --filter @poyetik/oracle exec node src/bin.ts help)`);
      return 2;
    }
    try {
      const text = settlingVectors(readJson(io, matrix, MAX_MATRIX_BYTES));
      for (const line of text.slice(0, -1).split("\n")) {
        io.out(line);
      }
      return 0;
    } catch (error) {
      io.err(`error: ${oneLine(`settling vectors not written from ${matrix}: ${error instanceof Error ? error.message : String(error)}`)}`);
      return 1;
    }
  }
  if (mode === "visual") {
    if (!isPair(rest)) {
      io.err(
        `error: visual expects <visual conformance dir> <dir of exported images>, got ${String(rest.length)} argument(s) (see: pnpm --filter @poyetik/oracle exec node src/bin.ts help)`,
      );
      return 2;
    }
    const [visual, images] = rest;
    return report(io, `visual oracle failed on ${visual} against ${images}`, () =>
      judgeVisual({
        cases: caseFiles(io, join(visual, "cases"), (path) => readText(io, path, MAX_VISUAL_CASE_BYTES)),
        references: readExactText(io, join(visual, "references.json"), MAX_VISUAL_REFERENCES_BYTES),
        exported: new Set(io.list(images).filter((file) => file.endsWith(IMAGES_EXTENSION)).map((file) => file.slice(0, -IMAGES_EXTENSION.length))),
        withImages: (name, check) => io.withFile(join(images, `${name}${IMAGES_EXTENSION}`), check),
        commands: {
          export: `cargo run -p visual-cli -- export ${shellWord(visual)} ${shellWord(images)}`,
          bless: `cargo run -p visual-cli -- bless ${shellWord(visual)}`,
          read: (path) => `cargo run -p visual-cli -- read ${shellWord(path)}`,
          restore: (path) => `git checkout HEAD -- ${shellWord(path)}`,
        },
        casesDir: join(visual, "cases"),
      }),
    );
  }
  if (!isPair(args)) {
    io.err(
      `error: expected <conformance dir> <dir of exported WAV files>, or visual <visual conformance dir> <dir of exported images>, got ${String(args.length)} argument(s) (see: pnpm --filter @poyetik/oracle exec node src/bin.ts help)`,
    );
    return 2;
  }
  const [conformance, wavs] = args;
  return report(io, `oracle failed on ${conformance} against ${wavs}`, () =>
    judge({
      cases: caseFiles(io, join(conformance, "cases"), (path) => readText(io, path, MAX_CASE_BYTES)),
      references: readJson(io, join(conformance, "references.json"), MAX_REFERENCES_BYTES),
      expectations: readJson(io, join(conformance, "expectations.json"), MAX_EXPECTATIONS_BYTES),
      wavs: byName(io, wavs, ".wav", (path) => io.readBytes(path, MAX_WAV_BYTES)),
      dir: conformance,
      commands: {
        export: `cargo run -p audio-cli -- export ${shellWord(conformance)} ${shellWord(wavs)}`,
        bless: "cargo xtask bless",
        restore: (...paths) => `git checkout HEAD -- ${paths.map(shellWord).join(" ")}`,
      },
    }),
  );
}

/**
 * Prints the verdict `judgement` gives, one safe line per case or problem; returns 0 when it
 * found no problem, else 1 after one `error:` line saying `failed` and how many problems,
 * and 1 after one `error:` line when an input cannot be read.
 */
function report(io: Io, failed: string, judgement: () => Verdict): number {
  try {
    const verdict = judgement();
    for (const line of verdict.lines) {
      io.out(oneLine(line));
    }
    if (verdict.failures > 0) {
      io.err(`error: ${oneLine(`${failed}: ${String(verdict.failures)} problem(s)`)}`);
      return 1;
    }
    return 0;
  } catch (error) {
    io.err(`error: ${oneLine(error instanceof Error ? error.message : String(error))}`);
    return 1;
  }
}

/** A stream, as far as its errors go. */
interface Failing {
  /** Registers `listener` for the stream's `error` events (its result is not used). */
  readonly on: (event: "error", listener: (error: Error) => void) => unknown;
}

/**
 * Applies the stream part of the command-line contract, as the Rust tools do:
 * - a closed `stdout` (a reader gone, as with `| head`) is never an error: what nobody
 *   reads is dropped, and the exit code stays the outcome of the judgement;
 * - any other `stdout` error is one `error:` line on `stderr`, then `failed` (which
 *   makes the exit code tell a failure), never a stack trace;
 * - a broken `stderr` is ignored: nothing more can be said, and the exit code still tells.
 */
export function guardStreams(stdout: Failing, stderr: Failing & { readonly write: (text: string) => unknown }, failed: () => void): void {
  stderr.on("error", () => {
    // Nothing to do: the exit code still tells.
  });
  stdout.on("error", (error) => {
    const code = "code" in error && typeof error.code === "string" ? error.code : undefined;
    if (code === "EPIPE") {
      return;
    }
    stderr.write(`error: cannot write to stdout: ${code ?? error.message}\n`);
    failed();
  });
}
