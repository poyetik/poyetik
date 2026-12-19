// The command-line contract of a package's scripts, on their real entry points run as
// processes: the helpers the script tests of each package that builds a module share
// (`@poyetik/wasm-build/testing/scripts`), so that every package runs its scripts alike;
// measured and mutated as the sources are (test/testing.test.ts).
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

/** The longest a process of these tests may run, in milliseconds: Node starts in well under a second. */
export const LIMIT_MS = 30_000;

/** What a script run printed, and its exit code (null when a signal ended it). */
export interface Ran {
  /** Its exit code. */
  readonly status: number | null;
  /** What it wrote on stdout. */
  readonly stdout: string;
  /** What it wrote on stderr. */
  readonly stderr: string;
}

/** Runs the scripts of one package, by the name of each entry point in its `scripts/`. */
export interface Scripts {
  /** The path of the entry point `script`. */
  readonly entryPoint: (script: string) => string;
  /** Runs `script` with `args` and the environment `env` added to the test's. */
  readonly run: (script: string, args: readonly string[], env: Readonly<Record<string, string>>) => Ran;
  /**
   * Runs `script` with `args`, its stdout's reader gone before it writes (as with
   * `| head -0`); resolves to its exit code and its stderr.
   */
  readonly runClosed: (script: string, args: readonly string[]) => Promise<{ status: number | null; stderr: string }>;
  /**
   * Runs `hint` (a command a hint of the scripts names) as a user would: by a POSIX shell, from
   * a subdirectory of a workspace whose path holds a space and quotes, the package linked into
   * it, with a home of the workspace's own, where pnpm finds no user configuration, and none of
   * the outer pnpm's settings ({@link withoutPackageSettings}).
   */
  readonly runHint: (hint: string) => Ran;
}

/**
 * `env` without the variables through which an outer pnpm or npm passes its settings and its
 * package to the commands it runs (`npm_*`, `pnpm_*`, in either case), which pnpm reads as
 * configuration: a hint run by a test sees no setting of the run that started the test, as a
 * user's shell would. `PNPM_HOME`, where pnpm itself is installed, is kept.
 */
export function withoutPackageSettings(env: NodeJS.ProcessEnv): NodeJS.ProcessEnv {
  return Object.fromEntries(Object.entries(env).filter(([name]) => !/^(npm|pnpm)_/i.test(name) || name === "PNPM_HOME"));
}

/** The folder a scratch workspace holds the package in, as its `pnpm-workspace.yaml` lists it. */
const LINKED = "packages";

/**
 * The scripts of the package whose directory is `root`, each process bounded in time, since
 * a synchronous spawn cannot be interrupted by a test's own timeout.
 * @param root The package's directory, as a URL ending with `/`.
 * @returns How to run its scripts.
 */
export function scriptsOf(root: URL): Scripts {
  const entryPoint = (script: string): string => fileURLToPath(new URL(`scripts/${script}`, root));
  return {
    entryPoint,
    runHint: (hint) => {
      // Its real path: the system's temporary folder may be a link.
      const workspace = realpathSync(mkdtempSync(join(tmpdir(), "wasm-build-it's \"here\" ")));
      try {
        const subdirectory = join(workspace, "sub", "it's here");
        mkdirSync(subdirectory, { recursive: true });
        mkdirSync(join(workspace, LINKED));
        writeFileSync(join(workspace, "pnpm-workspace.yaml"), `packages:\n  - ${LINKED}/*\n`);
        symlinkSync(fileURLToPath(root), join(workspace, LINKED, "package"));
        const { status, stdout, stderr } = spawnSync("sh", ["-c", hint], {
          cwd: subdirectory,
          env: { ...withoutPackageSettings(process.env), HOME: workspace, XDG_CONFIG_HOME: workspace },
          encoding: "utf8",
          timeout: LIMIT_MS,
        });
        return { status, stdout, stderr };
      } finally {
        rmSync(workspace, { recursive: true });
      }
    },
    run: (script, args, env) => {
      const { status, stdout, stderr } = spawnSync(process.execPath, [entryPoint(script), ...args], {
        env: { ...process.env, ...env },
        encoding: "utf8",
        timeout: LIMIT_MS,
      });
      return { status, stdout, stderr };
    },
    runClosed: (script, args) =>
      new Promise((resolve) => {
        // No input: a script that reads its stdin reads its end at once, never waits.
        const child = spawn(process.execPath, [entryPoint(script), ...args], { stdio: ["ignore", "pipe", "pipe"], timeout: LIMIT_MS });
        child.stdout.destroy();
        // Decoded once whole, so that a character split between two chunks stays whole.
        const chunks: Buffer[] = [];
        child.stderr.on("data", (chunk: Buffer) => {
          chunks.push(chunk);
        });
        // No "error" listener: Node itself, which always starts, is what runs, so that a
        // failure to start it is no case of these tests; were it one, the unhandled error
        // would fail the test that ran it, naming it.
        child.on("close", (status) => {
          resolve({ status, stderr: new TextDecoder().decode(Buffer.concat(chunks)) });
        });
      }),
  };
}
