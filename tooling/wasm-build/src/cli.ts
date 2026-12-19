// The three build commands of a package's WebAssembly modules, with everything they touch
// injected: building the modules into its dist/ (pnpm build:wasm), checking that each is
// reproducible (pnpm test:reproducible), and building each with the IR of its crates
// emitted for the zero tests gate of cargo xtask check (pnpm test:ir). The entry points of
// each package (its scripts/build-wasm.ts, scripts/reproducible.ts and scripts/ir.ts) only
// wire them to the real process, files and cargo, with the package's modules.
import { createHash } from "node:crypto";
import { boundedLine } from "@poyetik/config/one-line";
import { join, resolve } from "node:path";
import { artifactPath, BuildError, cargoArgs, cargoHomeOf, commandFailure, commitHashOf, EMIT_IR, encodedRustflags, filesOf, irFilesOf, irProblem, privatePaths, reproducibilityProblems, sysrootOf, type Toolchain, type WasmModule } from "./wasm.ts";

/** What the commands need from the outside world. */
export interface Io {
  /** The environment of the process, passed on to cargo. */
  readonly env: Readonly<Record<string, string | undefined>>;
  /** The home directory of the user. */
  readonly home: string;
  /** The repository root, without a trailing slash. */
  readonly repository: string;
  /**
   * Runs `command` and returns its stdout (its stderr is shown as it comes); throws what
   * `execFileSync` throws when it fails.
   */
  readonly run: (command: string, args: readonly string[], options: { readonly cwd: string; readonly env: Readonly<Record<string, string | undefined>> }) => string;
  /** Reads a file. */
  readonly read: (path: string) => Uint8Array;
  /** Creates a directory and its parents, if missing. */
  readonly makeDirectory: (path: string) => void;
  /** Copies a file. */
  readonly copy: (from: string, to: string) => void;
  /** The directory temporary directories are created in, named when one cannot be. */
  readonly temporaryRoot: string;
  /** Creates a fresh, empty temporary directory whose name starts with `prefix`; returns its path. */
  readonly temporaryDirectory: (prefix: string) => string;
  /** Removes a directory and everything in it. */
  readonly remove: (path: string) => void;
  /** Writes a line on stdout. */
  readonly out: (line: string) => void;
  /** Writes a line on stderr. */
  readonly err: (line: string) => void;
}

/**
 * Runs `rustc` with `args` in the repository, so that it is the toolchain the repository
 * pins, and returns its stdout.
 * @throws {BuildError} when it fails.
 */
function rustc(io: Io, args: readonly string[]): string {
  try {
    return io.run("rustc", args, { cwd: io.repository, env: io.env });
  } catch (error) {
    throw new BuildError(commandFailure(`rustc ${args.join(" ")}`, error));
  }
}

/**
 * The toolchain that builds the module, asked of rustc.
 * @throws {BuildError} when rustc fails, or prints what is not understood.
 */
function toolchainOf(io: Io): Toolchain {
  const sysroot = sysrootOf(rustc(io, ["--print", "sysroot"]));
  return { sysroot, commit: commitHashOf(rustc(io, ["-vV"])) };
}

/**
 * Builds `module` reproducibly with `toolchain` in the target directory `targetDir`, given
 * its own variables whatever the environment holds, and rustc `extra` after the flags of
 * every build; returns cargo's messages.
 * @throws {BuildError} when cargo fails.
 */
function cargoBuild(io: Io, module: WasmModule, toolchain: Toolchain, targetDir: string, extra: readonly string[]): string {
  const env = {
    ...io.env,
    ...module.env,
    CARGO_ENCODED_RUSTFLAGS: [encodedRustflags(cargoHomeOf(io.env, io.home, io.repository), io.repository, toolchain), ...extra].join("\u001f"),
    CARGO_TARGET_DIR: targetDir,
  };
  try {
    return io.run("cargo", cargoArgs(module), { cwd: io.repository, env });
  } catch (error) {
    throw new BuildError(commandFailure(`cargo build of the ${module.label}`, error));
  }
}

/**
 * Builds `module` reproducibly with `toolchain` in the target directory `targetDir`, given
 * its own variables whatever the environment holds, and returns its path.
 * @throws {BuildError} when cargo fails, or does not report the module.
 */
function build(io: Io, module: WasmModule, toolchain: Toolchain, targetDir: string): string {
  return artifactPath(cargoBuild(io, module, toolchain, targetDir, []), module);
}

/** Why the file operation that threw `error` failed: its error code (`ENOSPC`), else its message. */
function why(error: unknown): string {
  const code: unknown = Reflect.get(Object(error), "code");
  return typeof code === "string" ? code : String(error);
}

/**
 * Runs the file operation `action`.
 * @throws {BuildError} saying it could not `what`, and why, when it fails.
 */
function onFiles<T>(what: string, action: () => T): T {
  try {
    return action();
  } catch (error) {
    throw new BuildError(`cannot ${what}: ${why(error)}`);
  }
}

/**
 * Runs `action`, turning any failure into one `error:` line and exit code 1: the
 * command-line contract allows no stack trace, whatever failed.
 */
function reported(io: Io, action: () => number): number {
  try {
    return action();
  } catch (error) {
    io.err(boundedLine("error: ", error instanceof BuildError ? error.message : `unexpected failure: ${String(error)}`, ""));
    return 1;
  }
}

/**
 * The command that runs the script `command` of the package `packageName` from any directory
 * of the workspace: the form every usage line and hint of these commands names.
 */
export function filteredCommand(packageName: string, command: string): string {
  return `pnpm --filter ${packageName} ${command}`;
}

/**
 * Reads the arguments of `command` (a script of the package `packageName`), which takes none
 * but `help` or one of `alone`: `undefined` when there are none or one of `alone` only, else
 * its exit code, after printing `usage` on stdout for `help`, or one usage error naming the
 * argument refused (the first, or the one after it), made safe on one line and pointing to the
 * help as it runs from any directory of the workspace ({@link filteredCommand}).
 */
function usage(io: Io, command: string, packageName: string, args: readonly string[], text: string, alone: readonly string[] = []): number | undefined {
  const [first, second] = args;
  if (first === undefined) {
    return undefined;
  }
  const takes = alone.length === 0 ? "no argument but help" : `no argument but help or one of ${alone.join(", ")}`;
  const refuse = (refused: string): number => {
    io.err(boundedLine("error: ", `${command} takes ${takes}, not "${refused}"`, ` (see: ${filteredCommand(packageName, command)} help)`));
    return 2;
  };
  if (first !== "help" && !alone.includes(first)) {
    return refuse(first);
  }
  if (second !== undefined) {
    return refuse(second);
  }
  if (first !== "help") {
    return undefined;
  }
  io.out(text);
  return 0;
}

/**
 * A package's modules: at least one, its default module first (the one `pnpm build:wasm
 * --default` builds, as a check of one module does).
 */
export type Modules = readonly [WasmModule, ...WasmModule[]];

/**
 * The target directory `pnpm build:wasm` builds `module` in: one per module, named after
 * its file, in `wasm-build/` of the directory cargo would use (`CARGO_TARGET_DIR`, relative
 * to the repository, or the repository's `target`). A module's variables are inputs of the
 * crates that read them (`POYETIK_ENGINE_BLOCK`): sharing one directory, every module would
 * rebuild them all, every time.
 */
function targetDirOf(io: Io, module: WasmModule): string {
  return join(cargoTargetOf(io), "wasm-build", module.file);
}

/**
 * The directory cargo would use: `CARGO_TARGET_DIR`, relative to the repository, or the
 * repository's `target`.
 * @throws {BuildError} when `CARGO_TARGET_DIR` is empty, which cargo refuses (cargo 1.99.1),
 * with cargo's reason: read as no value, it would put the builds at the repository's root.
 */
function cargoTargetOf(io: Io): string {
  const configured = io.env["CARGO_TARGET_DIR"];
  if (configured === "") {
    throw new BuildError("the target directory is set to an empty string in the `CARGO_TARGET_DIR` environment variable");
  }
  return resolve(io.repository, configured ?? "target");
}

/**
 * `pnpm build:wasm [<file> | --default]`: builds each of `modules` in turn, or only the one
 * whose file is `<file>`, or only the default one (the first), each in a target directory of
 * its own ({@link targetDirOf}), and copies each into `dist`, to its file and its copies, as
 * it is built; returns the exit code. `packageName` is the package's, which its usage names.
 */
export function buildMain(io: Io, args: readonly string[], dist: string, modules: Modules, packageName: string): number {
  const files = modules.map((module) => module.file);
  const lines = modules.map((module) => `\n  build the ${module.label} reproducibly into ${filesOf(module).map((file) => join(dist, file)).join(" and ")}`);
  const answered = usage(
    io,
    "build:wasm",
    packageName,
    args,
    `usage: ${filteredCommand(packageName, "build:wasm")} [help | <file> | --default]${lines.join("")}\n  given a module's file (${files.join(", ")}), build that module alone\n  given --default, build the default module alone (${modules[0].file})`,
    [...files, "--default"],
  );
  if (answered !== undefined) {
    return answered;
  }
  return reported(io, () => {
    const toolchain = toolchainOf(io);
    onFiles(`create ${dist}`, () => {
      io.makeDirectory(dist);
    });
    const chosen = args[0] === "--default" ? [modules[0]] : modules.filter((module) => module.file === args[0]);
    // No argument builds every module; an argument names one (usage refused any other).
    for (const module of args[0] === undefined ? modules : chosen) {
      const artifact = build(io, module, toolchain, targetDirOf(io, module));
      for (const file of filesOf(module)) {
        const target = join(dist, file);
        onFiles(`copy ${artifact} to ${target}`, () => {
          io.copy(artifact, target);
        });
      }
    }
    return 0;
  });
}

/**
 * `pnpm test:reproducible`: builds each of `modules` twice, in two fresh target
 * directories shared by the modules (removed whatever the outcome), the second time in the
 * reverse order of the first, so that bytes depending on the build order differ, and
 * checks that both
 * builds are the same bytes and that neither holds a path of this machine. Prints, for each
 * module, the SHA-256 of a reproducible one, to compare across machines, or each problem of
 * one that is not, then that it is not; then, when any is not, one `error:` line counting
 * them. Returns the exit code. `packageName` is the package's, which its usage names.
 */
export function reproducibleMain(io: Io, args: readonly string[], modules: Modules, packageName: string): number {
  const answered = usage(
    io,
    "test:reproducible",
    packageName,
    args,
    `usage: ${filteredCommand(packageName, "test:reproducible")} [help]\n  build the ${modules.map((module) => module.label).join(", the ")} twice, in two fresh target directories shared by the modules, the second time in reverse order, and check that both builds of each are the same bytes, holding no path of this machine`,
  );
  if (answered !== undefined) {
    return answered;
  }
  const dirs: string[] = [];
  const temporary = (side: string): string => {
    const dir = onFiles(`create a temporary directory in ${io.temporaryRoot}`, () => io.temporaryDirectory(`${modules[0].package}-${side}-`));
    dirs.push(dir);
    return dir;
  };
  const outcome = reported(io, () => {
    const targets = [temporary("a"), temporary("b")] as const;
    const toolchain = toolchainOf(io);
    const paths = privatePaths(io.repository, cargoHomeOf(io.env, io.home, io.repository), io.home, toolchain.sysroot);
    const built = (module: WasmModule, target: string): Uint8Array => {
      const path = build(io, module, toolchain, target);
      return onFiles(`read ${path}`, () => io.read(path));
    };
    // The second builds in the reverse order of the first: a module's bytes that depended
    // on the modules built before it in the same directory would differ.
    const firsts = modules.map((module) => ({ module, first: built(module, targets[0]) }));
    const pairs = [...firsts].reverse().map((pair) => ({ ...pair, second: built(pair.module, targets[1]) }));
    let failing = 0;
    for (const { module, first, second } of pairs.reverse()) {
      const problems = reproducibilityProblems(first, second, paths, module);
      if (problems.length > 0) {
        failing += 1;
        problems.forEach(io.out);
        io.out(`the ${module.label} is not reproducible (${String(problems.length)} problem(s))`);
      } else {
        io.out(`the ${module.label} is reproducible: sha256 ${createHash("sha256").update(first).digest("hex")}`);
      }
    }
    if (failing > 0) {
      io.err(`error: ${String(failing)} of ${String(modules.length)} module(s) not reproducible`);
      return 1;
    }
    return 0;
  });
  const removed = dirs.map((dir) =>
    reported(io, () => {
      onFiles(`remove ${dir}`, () => {
        io.remove(dir);
      });
      return 0;
    }),
  );
  return Math.max(outcome, ...removed);
}

/**
 * `pnpm test:ir`: builds each of `modules` in turn as `pnpm build:wasm` does, in its target
 * directory ({@link targetDirOf}), then again with the LLVM IR of its crates emitted
 * ({@link EMIT_IR}), in a target directory of its own, `ir/<file>` of the one cargo would
 * use, kept for the gate that reads it; checks that both builds are the same bytes, and
 * prints, for each module that is, one JSON line: its file, the path of its build with the
 * IR and the paths of that IR ({@link irFilesOf}), which `cargo xtask check`'s zero tests
 * gate reads; for each that is not, why. When any is not, one `error:` line counting them.
 * Returns the exit code. `packageName` is the package's, which its usage names.
 */
export function irMain(io: Io, args: readonly string[], modules: Modules, packageName: string): number {
  const answered = usage(
    io,
    "test:ir",
    packageName,
    args,
    `usage: ${filteredCommand(packageName, "test:ir")} [help]\n  build the ${modules.map((module) => module.label).join(", the ")} again with the IR of their crates emitted, check that each is the same bytes as its build, and print where its IR is`,
  );
  if (answered !== undefined) {
    return answered;
  }
  return reported(io, () => {
    const toolchain = toolchainOf(io);
    const read = (path: string): Uint8Array => onFiles(`read ${path}`, () => io.read(path));
    let failing = 0;
    for (const module of modules) {
      const built = read(build(io, module, toolchain, targetDirOf(io, module)));
      const messages = cargoBuild(io, module, toolchain, join(cargoTargetOf(io), "ir", module.file), [EMIT_IR]);
      const wasm = artifactPath(messages, module);
      const problem = irProblem(built, read(wasm), module);
      if (problem === undefined) {
        io.out(JSON.stringify({ file: module.file, wasm, ir: irFilesOf(messages, wasm, module) }));
      } else {
        failing += 1;
        io.out(problem);
      }
    }
    if (failing > 0) {
      io.err(`error: ${String(failing)} of ${String(modules.length)} module(s) differ when built with their IR emitted`);
      return 1;
    }
    return 0;
  });
}

/**
 * Makes a closed `stream` (a reader gone, as with `| head`) harmless: what nobody reads
 * is dropped, and the exit code stays the outcome of the command. Any other stream error
 * is given to `fail` as one `error:` line, never thrown: thrown from an event, it would
 * end the process with a stack trace.
 */
export function ignoreClosedReader(stream: ErrorEvents, fail: (line: string) => void): void {
  stream.on("error", (error) => {
    if (why(error) !== "EPIPE") {
      fail(boundedLine("error: ", `cannot write to stdout: ${why(error)}`, ""));
    }
  });
}

/**
 * Guards stdout for an entry point: a closed reader is harmless, and any other stream
 * error is one `error:` line given to `err` (the entry point's stderr) and exit code 1,
 * given to `exit` ({@link ignoreClosedReader}).
 */
export function guardStdout(stream: ErrorEvents, err: (line: string) => void, exit: (code: number) => void): void {
  ignoreClosedReader(stream, (line) => {
    err(line);
    exit(1);
  });
}

/** A stream that reports its errors as events, as stdout does. */
export interface ErrorEvents {
  /** Adds the listener of its `error` events. */
  readonly on: (event: "error", listener: (error: Error) => void) => unknown;
}

/** What an entry point reports to: its process's stdout, stderr and exit code. */
export interface EntryProcess {
  /** The stdout the command writes to. */
  readonly stdout: ErrorEvents;
  /** Writes a line on stderr. */
  readonly err: (line: string) => void;
  /** Sets the exit code of the process. */
  readonly exit: (code: number) => void;
}

/**
 * Runs `main` as the whole of an entry point: guards stdout first ({@link guardStdout}),
 * so that no entry point can forget it, then sets the exit code to what `main` returns.
 */
export function runEntryPoint(entry: EntryProcess, main: () => number): void {
  guardStdout(entry.stdout, entry.err, entry.exit);
  entry.exit(main());
}
