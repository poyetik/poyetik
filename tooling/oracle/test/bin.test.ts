import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { manifestScripts } from "@poyetik/config/manifest";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { chosen, readVectors } from "../src/settling.ts";
import { parseVisualCase } from "../src/visual-inputs.ts";
import { blessedReferences, exportedImages, imageHashOf, renders } from "./fixtures.ts";
import { inCheckout } from "@poyetik/config/checkout";

// Runs the real entry point (disk, process) on a corpus in a temporary directory.
/** The temporary directory of the current test, created before and removed after each one. */
let dir = "";
/** The real `process.argv`, restored after each test since `runBin` overwrites it. */
const argv = process.argv;

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "oracle-"));
  vi.resetModules();
  process.exitCode = undefined;
});

afterEach(() => {
  // Each run installs its stream listeners again: keep none from one test to the next.
  process.stdout.removeAllListeners("error");
  process.stderr.removeAllListeners("error");
  rmSync(dir, { recursive: true, force: true });
  process.argv = argv;
  process.exitCode = undefined;
  vi.restoreAllMocks();
});

/** Runs `node src/bin.ts <args>` in this process, capturing its output. */
async function runBin(args: string[]): Promise<{ stdout: string; stderr: string }> {
  let stdout = "";
  let stderr = "";
  vi.spyOn(process.stdout, "write").mockImplementation((chunk) => {
    stdout += String(chunk);
    return true;
  });
  vi.spyOn(process.stderr, "write").mockImplementation((chunk) => {
    stderr += String(chunk);
    return true;
  });
  process.argv = ["node", "bin.ts", ...args];
  await import("../src/bin.ts");
  return { stdout, stderr };
}

/** Writes a corpus of one valid case, `tone`, in the test's directory: its case file, references, expectations and WAV files. */
function writeCorpus(): void {
  const { wavs, hashes } = renders(1, 32, 8000, 1000);
  mkdirSync(join(dir, "conf", "cases"), { recursive: true });
  mkdirSync(join(dir, "wav"));
  writeFileSync(join(dir, "conf", "cases", "tone.json"), JSON.stringify({ sample_rate: 8000, frames: 32 }));
  writeFileSync(join(dir, "conf", "references.json"), JSON.stringify({ tone: hashes }));
  writeFileSync(
    join(dir, "conf", "expectations.json"),
    JSON.stringify({ tone: { sample_rate: 8000, frames: 32, channels: [{ sine: { frequency: 1000, amplitude: 1, phase: 0 } }] } }),
  );
  for (const [format, bytes] of wavs) {
    writeFileSync(join(dir, "wav", `tone.${format}.wav`), bytes);
  }
}

/** The shared rejection corpus of case files, found by walking up: the tests also run from a copy of the package, deeper in the repository. */
function invalidCases(): string {
  return inCheckout("conformance/invalid/cases/", new URL(import.meta.url)).pathname;
}

test("judges a corpus on disk", async () => {
  writeCorpus();
  const { stdout, stderr } = await runBin([join(dir, "conf"), join(dir, "wav")]);
  expect(stdout).toMatch(/^ok {7}tone binary64 [0-9a-f]{64} \(1 channel\(s\), sine error .+\)\nok {7}tone binary64-as-binary32 .+\nok {7}tone binary32 .+\n$/);
  expect(stderr).toBe("");
  expect(process.exitCode).toBe(0);
});

test("refuses every case of the shared rejection corpus, read from disk as audio-cli reads it", async () => {
  const names = readdirSync(invalidCases()).filter((name) => name.endsWith(".json"));
  expect(names.length).toBeGreaterThanOrEqual(8);
  for (const name of names) {
    // The corpus of one valid case, whose case file is replaced by the invalid one: the
    // case file alone is at fault.
    rmSync(join(dir, "conf"), { recursive: true, force: true });
    rmSync(join(dir, "wav"), { recursive: true, force: true });
    writeCorpus();
    const file = join(dir, "conf", "cases", "tone.json");
    copyFileSync(join(invalidCases(), name), file);
    vi.resetModules();
    const { stdout, stderr } = await runBin([join(dir, "conf"), join(dir, "wav")]);
    expect(process.exitCode, name).toBe(1);
    expect(stdout, name).not.toMatch(/^ok /m);
    expect(
      lines(`${stdout}${stderr}`).some((line) => line.startsWith("FAIL     tone: invalid conformance input: tone") || line === `error: cannot read ${file}: larger than 65536 bytes`),
      `${name}: ${stdout}${stderr}`,
    ).toBe(true);
    vi.restoreAllMocks();
  }
});

/** The lines of `text`, without their newlines. */
function lines(text: string): string[] {
  return text.split("\n");
}

/** The shared rejection corpus of visual case files, found by walking up as {@link invalidCases} is. */
function invalidVisualCases(): string {
  return join(invalidCases(), "..", "..", "visual", "invalid", "cases");
}

/**
 * Writes a visual corpus of one valid case, `square` (3 × 2 pixels, one image), in the test's
 * directory: its case file and reference in `vis`, its exact images in `out`; returns those
 * images and their hash.
 */
function writeVisualCorpus(): { readonly bytes: Uint8Array; readonly hash: string } {
  const text = JSON.stringify({ rate: [25, 1], width: 3, height: 2, first: 0, images: 1, square: { side: 32_768, cycle: [2, 1] } });
  const declared = parseVisualCase(text, "square");
  const bytes = exportedImages(declared);
  const hash = imageHashOf(declared, bytes);
  mkdirSync(join(dir, "vis", "cases"), { recursive: true });
  mkdirSync(join(dir, "out"), { recursive: true });
  writeFileSync(join(dir, "vis", "cases", "square.json"), text);
  writeFileSync(join(dir, "vis", "references.json"), blessedReferences({ square: hash }));
  writeFileSync(join(dir, "out", "square.rgba32f"), bytes);
  return { bytes, hash };
}

test("refuses every case of the shared visual rejection corpus, read from disk as visual-cli reads it", async () => {
  const names = readdirSync(invalidVisualCases()).filter((name) => name.endsWith(".json"));
  expect(names.length).toBeGreaterThanOrEqual(30);
  for (const name of names) {
    // The corpus of one valid case, whose case file is replaced by the invalid one: the
    // case file alone is at fault.
    rmSync(join(dir, "vis"), { recursive: true, force: true });
    rmSync(join(dir, "out"), { recursive: true, force: true });
    writeVisualCorpus();
    const file = join(dir, "vis", "cases", "square.json");
    copyFileSync(join(invalidVisualCases(), name), file);
    vi.resetModules();
    const { stdout, stderr } = await runBin(["visual", join(dir, "vis"), join(dir, "out")]);
    expect(process.exitCode, name).toBe(1);
    expect(stdout, name).not.toMatch(/^ok /m);
    expect(
      lines(`${stdout}${stderr}`).some(
        (line) => /^FAIL {5}square: invalid conformance input: square\b/u.test(line) || line === `error: cannot read ${file}: larger than 65536 bytes` || line.startsWith(`error: ${file}: `),
      ),
      `${name}: ${stdout}${stderr}`,
    ).toBe(true);
    vi.restoreAllMocks();
  }
});

test("judges a visual corpus on disk, its images read from the exported file, and fails one wrong bit", async () => {
  const { bytes, hash } = writeVisualCorpus();
  expect(await runBin(["visual", join(dir, "vis"), join(dir, "out")])).toStrictEqual({ stdout: `ok       square ${hash}\n`, stderr: "" });
  expect(process.exitCode).toBe(0);
  // Pixel 0 of row 0 is half covered, 0.5 (0x3f000000); its last byte, flipped in its lowest
  // bit, gives 0x3e000000.
  expect(new DataView(bytes.buffer).getUint32(0, true)).toBe(0x3f00_0000);
  bytes[3] = (bytes[3] ?? 0) ^ 0x01;
  writeFileSync(join(dir, "out", "square.rgba32f"), bytes);
  vi.resetModules();
  const failed = await runBin(["visual", join(dir, "vis"), join(dir, "out")]);
  expect(failed.stdout).toBe("FAIL     square.rgba32f: image 0, row 0, column 0, red: 0x3e000000, not 0x3f000000: a defect of the renderer or of the oracle: fix it, never bless the reference to hide it\n");
  expect(failed.stderr).toBe(`error: visual oracle failed on ${join(dir, "vis")} against ${join(dir, "out")}: 1 problem(s)\n`);
  expect(process.exitCode).toBe(1);
});

test("fails a visual run whose images cannot be listed, naming the directory", async () => {
  writeVisualCorpus();
  rmSync(join(dir, "out"), { recursive: true });
  expect(await runBin(["visual", join(dir, "vis"), join(dir, "out")])).toStrictEqual({ stdout: "", stderr: `error: cannot list ${join(dir, "out")}: ENOENT\n` });
  expect(process.exitCode).toBe(1);
});

test("fails a visual run whose exported file is not a regular file, naming it", async () => {
  writeVisualCorpus();
  const file = join(dir, "out", "square.rgba32f");
  rmSync(file);
  mkdirSync(file);
  expect(await runBin(["visual", join(dir, "vis"), join(dir, "out")])).toStrictEqual({ stdout: "", stderr: `error: cannot read ${file}: not a regular file\n` });
  expect(process.exitCode).toBe(1);
});

test("fails with its message on stderr", async () => {
  const { stdout, stderr } = await runBin([join(dir, "missing"), dir]);
  expect(stdout).toBe("");
  expect(stderr).toBe(`error: cannot list ${join(dir, "missing", "cases")}: ENOENT\n`);
  expect(process.exitCode).toBe(1);
});

test("refuses a case file that is not UTF-8, with one error line naming it", async () => {
  mkdirSync(join(dir, "conf", "cases"), { recursive: true });
  mkdirSync(join(dir, "wav"));
  const file = join(dir, "conf", "cases", "tone.json");
  const text = new TextEncoder().encode(JSON.stringify({ sample_rate: 8000, frames: 32 }));
  text[1] = 0xff;
  writeFileSync(file, text);
  const { stdout, stderr } = await runBin([join(dir, "conf"), join(dir, "wav")]);
  expect(stdout).toBe("");
  expect(stderr).toBe(`error: ${file}: TypeError: The encoded data was not valid for encoding utf-8\n`);
  expect(process.exitCode).toBe(1);
});

/**
 * The names of the vectors of `text`, read as the file is read: one generation per test, its
 * output read back rather than generated again to compare (each plan is held to the oracle's by
 * the vectors' own test), so that a test's work is that of one rate's vectors, once.
 */
function vectorNames(text: string): unknown[] {
  return readVectors(text).map((vector): unknown => (typeof vector === "object" && vector !== null ? Reflect.get(vector, "name") : undefined));
}

/** The names of the cases chosen for 8 kHz, in their order. */
const NAMES_8K = chosen([8000]).map((choice) => choice.name);

// Each plan scans the under-read and conditions a fit, and each case's fewest frames are found by
// `vectorOf`'s upward search from its start plus the tail, by doubled gaps and then a bisection of
// the last: at most one plan past the probe for a start that does not move, and for a slow release
// up to the budget the generator's test derives; slow under Stryker's instrumentation, given its
// time.
test("prints the settling vectors of a matrix on disk", async () => {
  const matrix = { sample_rates: [8000] };
  const file = join(dir, "matrix.json");
  writeFileSync(file, JSON.stringify(matrix));
  const { stdout, stderr } = await runBin(["settling-vectors", file]);
  expect(vectorNames(stdout)).toStrictEqual(NAMES_8K);
  expect(stderr).toBe("");
  expect(process.exitCode).toBe(0);
}, 60_000);

// The same generation in a child, which runs the sources Stryker instruments: given its time too.
test("writes the file through the package's settling-vectors script only when the command succeeds, keeping it otherwise", () => {
  // The script itself, run by a shell from this package's folder, its two paths moved into the
  // test's directory: a failure must leave the file as it was, never emptied by the redirect.
  const script = manifestScripts(new URL("..", import.meta.url))["settling-vectors"];
  expect(script).toBe("node src/bin.ts settling-vectors ../../conformance/test-matrix.json > ../../spec/limited-settling-vectors.json.new && mv ../../spec/limited-settling-vectors.json.new ../../spec/limited-settling-vectors.json");
  const matrix = join(dir, "matrix.json");
  const file = join(dir, "vectors.json");
  const run = (): ReturnType<typeof spawnSync> =>
    spawnSync("sh", ["-c", String(script).replaceAll("../../conformance/test-matrix.json", matrix).replaceAll("../../spec/limited-settling-vectors.json", file)], { cwd: fileURLToPath(new URL("..", import.meta.url)), encoding: "utf8" });
  writeFileSync(file, "the file as it was\n");
  writeFileSync(matrix, JSON.stringify({ sample_rates: [0] }));
  expect(run().status).toBe(1);
  expect(readFileSync(file, "utf8")).toBe("the file as it was\n");
  writeFileSync(matrix, JSON.stringify({ sample_rates: [8000] }));
  expect(run().status).toBe(0);
  expect(vectorNames(readFileSync(file, "utf8"))).toStrictEqual(NAMES_8K);
  expect(readdirSync(dir).sort()).toStrictEqual(["matrix.json", "vectors.json"]);
}, 60_000);

test("rejects a usage error with one error line and exit code 2", async () => {
  const { stdout, stderr } = await runBin(["conf"]);
  expect(stdout).toBe("");
  expect(stderr).toBe("error: expected <conformance dir> <dir of exported WAV files>, or visual <visual conformance dir> <dir of exported images>, got 1 argument(s) (see: pnpm --filter @poyetik/oracle exec node src/bin.ts help)\n");
  expect(process.exitCode).toBe(2);
});

test.each(["../", "./"])("names, in a usage error, a command that runs as written from %s and prints the usage", async (directory) => {
  const { stderr } = await runBin([]);
  const hint = /\(see: (.+)\)\n$/.exec(stderr)?.[1];
  expect(hint).toBeDefined();
  const [program = "", ...args] = (hint ?? "").split(" ");
  const ran = spawnSync(program, args, { cwd: fileURLToPath(new URL(directory, import.meta.url)), encoding: "utf8" });
  expect([ran.status, ran.stdout, ran.stderr]).toStrictEqual([0, "usage: node src/bin.ts <conformance dir> <dir of exported WAV files>\n       node src/bin.ts visual <visual conformance dir> <dir of exported images>\n       node src/bin.ts settling-vectors <test matrix>\n       node src/bin.ts help\n(in tooling/oracle)\n", ""]);
});

test("prints its usage on stdout when asked", async () => {
  const { stdout, stderr } = await runBin(["help"]);
  expect(stdout).toBe("usage: node src/bin.ts <conformance dir> <dir of exported WAV files>\n       node src/bin.ts visual <visual conformance dir> <dir of exported images>\n       node src/bin.ts settling-vectors <test matrix>\n       node src/bin.ts help\n(in tooling/oracle)\n");
  expect(stderr).toBe("");
  expect(process.exitCode).toBe(0);
});

test("ignores a closed stdout", async () => {
  await runBin([]);
  expect(() => process.stdout.emit("error", Object.assign(new Error("write EPIPE"), { code: "EPIPE" }))).not.toThrow();
  expect(process.exitCode).toBe(2);
});

test("ignores a broken stderr, keeping the exit code of a usage error", async () => {
  await runBin([]);
  expect(() => process.stderr.emit("error", Object.assign(new Error("write EPIPE"), { code: "EPIPE" }))).not.toThrow();
  expect(process.exitCode).toBe(2);
});

test("reports any other stdout error as one error line and exit code 1", async () => {
  let stderr = "";
  await runBin(["help"]);
  vi.spyOn(process.stderr, "write").mockImplementation((chunk) => {
    stderr += String(chunk);
    return true;
  });
  expect(() => process.stdout.emit("error", Object.assign(new Error("write EIO"), { code: "EIO" }))).not.toThrow();
  expect(stderr).toBe("error: cannot write to stdout: EIO\n");
  expect(process.exitCode).toBe(1);
});

test("never hides the exit code of a usage error behind a stdout error", async () => {
  await runBin([]);
  expect(() => process.stdout.emit("error", Object.assign(new Error("write EIO"), { code: "EIO" }))).not.toThrow();
  expect(process.exitCode).toBe(2);
});
