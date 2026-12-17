/**
 * The verdict of the oracle on a conformance corpus: for every case and every render
 * format, the WAV file the engine wrote must declare the case's rate and duration and the
 * format's sample width, hash to the reference of that format, and contain the expected
 * signal within the bound of that format.
 */

import { RENDER_FORMATS, sampleBits, type RenderFormat } from "./format.ts";
import { renderHash, STRICT } from "./hash.ts";
import { InputError, parseCase, parseExpectations, parseReferences, type Case, type Expectation } from "./inputs.ts";
import { describe, judgeQuality, UNMEASURED, worst, type Levels } from "./quality.ts";
import { aboveCeiling, judgeLimited, latency, limitedPlan, needMargin, unsilenced, type LimitedPlan } from "./limited.ts";
import { amplitudeOf, channel, inputErrorBound, sineError, type Sine } from "./signal.ts";
import { Lines, notBlessed, type Verdict } from "./verdict.ts";
import { WavError, parseWav, type Wav } from "./wav.ts";

/** Everything the oracle reads, as found on disk. */
export interface Corpus {
  /** Case name → the text of its case file, parsed by `parseCase` (which needs the text of its numbers). */
  readonly cases: ReadonlyMap<string, string>;
  /** The parsed JSON of `references.json`. */
  readonly references: unknown;
  /** The parsed JSON of `expectations.json`. */
  readonly expectations: unknown;
  /** `<case>.<format>` (the file name without `.wav`) → the bytes of that WAV file. */
  readonly wavs: ReadonlyMap<string, Uint8Array>;
  /** The conformance directory, as a remedy names a file in it. */
  readonly dir: string;
  /** The commands a remedy names, runnable from where the oracle runs. */
  readonly commands: AudioCommands;
}

/** The commands the audio verdict's remedies name, for the directories the oracle judges. */
export interface AudioCommands {
  /** Exports the WAV files of every case again (`audio-cli export`). */
  readonly export: string;
  /** Rewrites the references (`cargo xtask bless`), for a new case only. */
  readonly bless: string;
  /** Restores the files at the paths given from the last commit. */
  readonly restore: (...paths: readonly string[]) => string;
}

/**
 * A problem of one render, and its kind, which decides its remedy: a `stale` WAV file,
 * unreadable or not of the case's or the format's shape, which an earlier or interrupted export
 * leaves, and an export again remedies; one not of the shape the case's `expected`ations say,
 * which an export again remedies too, unless the expectations disagree with the case; any other
 * problem (a hash, a level, a sample) a `defect`, which no export or bless remedies.
 */
interface Problem {
  /** The problem, as its line says it. */
  readonly text: string;
  /** What remedies it. */
  readonly kind: "stale" | "expected" | "defect";
}

/** The result of judging one render: its summary when it passes, else its problems. */
type Judgement = { readonly ok: string } | { readonly problems: readonly Problem[] };

/** One render of a case to judge: its format, its WAV file and its reference hash. */
interface Render {
  /** The render format. */
  readonly format: RenderFormat;
  /** The bytes of its WAV file. */
  readonly bytes: Uint8Array;
  /** Its reference hash. */
  readonly reference: string;
}

/**
 * What a case's channels must hold, its expectation joined with its output stage: limited
 * channels and their plans, sines, or unmeasured channels silent over their first `silent`
 * frames (the latency of a protected output stage, 0 for a raw one).
 */
export type Joined = { readonly plans: readonly LimitedPlan[] } | { readonly sines: readonly Sine[] } | { readonly silent: number };

/**
 * A sine's frequency, amplitude, phase and cables (none for a single sine), as one key: two
 * sines are the same exactly when their keys are, a sum of cables never the same as one
 * oscillator of its amplitude, since their bounds differ.
 */
function sineKey(sine: Sine): string {
  return JSON.stringify([sine.frequency, amplitudeOf(sine), sine.phase, sine.cables ?? null]);
}

/**
 * A case joined with its expectation, or why the corpus cannot be judged, a fault of the
 * corpus rather than of a render. An unmeasured case is unmeasured on every channel, held to
 * its hash, to silence over the latency of its output stage and, through a protected one,
 * every sample to the ceiling. Otherwise, a protected case limits every channel by one gain
 * (decision 12: the channels are linked), so each of its
 * channels must be the same limited sine, judged by the plan the oracle derives for it
 * (`limitedPlan`, which may refuse it); a raw case has no limiter, so each of its channels
 * must be a sine.
 */
export function join(declared: Case, expectation: Expectation): Joined | string {
  const unmeasured = expectation.channels.filter((expected) => "unmeasured" in expected).length;
  if (unmeasured > 0) {
    if (unmeasured < expectation.channels.length) {
      return "an unmeasured case is unmeasured on every channel";
    }
    return { silent: declared.output.mode === "raw" ? 0 : latency(declared.output, declared.rate) };
  }
  const sines = expectation.channels.flatMap((expected) => ("sine" in expected ? [expected.sine] : []));
  const limited = expectation.channels.flatMap((expected) => ("limited" in expected ? [expected.limited] : []));
  if (declared.output.mode === "raw") {
    return limited.length === 0 ? { sines } : "a limited channel needs a protected output";
  }
  if (sines.length > 0 || new Set(limited.map(sineKey)).size > 1) {
    return "a protected output links its channels: every channel must be the same limited sine";
  }
  const plans: LimitedPlan[] = [];
  for (const sine of limited) {
    const plan = limitedPlan(declared.output, declared.rate, declared.frames, sine, needMargin(declared.output, declared.rate));
    if (typeof plan === "string") {
      return plan;
    }
    plans.push(plan);
  }
  return { plans };
}

/** Judges one render of a case whose inputs are all present, read and joined (`joined`). */
function judgeRender(declared: Case, expectation: Expectation, joined: Joined, render: Render): Judgement {
  let wav;
  try {
    wav = parseWav(render.bytes);
  } catch (error) {
    if (error instanceof WavError) {
      return { problems: [{ text: error.message, kind: "stale" }] };
    }
    throw error;
  }
  const shapes: Problem[] = [];
  const shape = (what: string, kind: Problem["kind"], actual: number, expected: number): void => {
    if (actual !== expected) {
      shapes.push({ text: `${what}: the WAV file has ${String(actual)}, expected ${String(expected)}`, kind });
    }
  };
  shape("sample rate (case)", "stale", wav.rate, declared.rate);
  shape("sample rate (expectations)", "expected", wav.rate, expectation.rate);
  shape("frames (case)", "stale", wav.frames, declared.frames);
  shape("frames (expectations)", "expected", wav.frames, expectation.frames);
  shape("channels (expectations)", "expected", wav.channels, expectation.channels.length);
  shape("bits per sample (format)", "stale", wav.bits, sampleBits(render.format));
  if (shapes.length > 0) {
    // A file not of its case's shape says nothing of the engine: its hash cannot be the
    // reference's, which hashes the case's shape (the render hash refuses a rate the engine
    // does not run at, and a sample width not its format's), and its signal is not the case's,
    // so that a problem of either would name a defect where an export again is the remedy.
    // Past it, the file has one channel per expected channel, each judged by its own.
    return { problems: shapes };
  }
  const problems: string[] = [];
  const hash = renderHash(wav, render.format, STRICT);
  if (hash !== render.reference) {
    problems.push(`hash: the WAV file hashes to ${hash}, the reference is ${render.reference}`);
  }
  const said =
    "plans" in joined
      ? judgeLimitedChannels(wav, joined.plans, render.format, problems)
      : "sines" in joined
        ? judgeSines(wav, joined.sines, render.format, problems)
        : judgeUnmeasured(wav, joined.silent, declared.output.mode === "protected" ? render.format : null, problems);
  return problems.length > 0 ? { problems: problems.map((text) => ({ text, kind: "defect" })) } : { ok: `${hash} (${String(wav.channels)} channel(s), ${said})` };
}

/** Judges each channel of `wav` limited by its plan of `plans`, adding their problems to `problems`; says each passing channel's fundamental and THD+N. */
function judgeLimitedChannels(wav: Wav, plans: readonly LimitedPlan[], format: RenderFormat, problems: string[]): string {
  const notes: string[] = [];
  plans.forEach((plan, index) => {
    const limited = judgeLimited(channel(wav, index), plan, format);
    if ("problems" in limited) {
      problems.push(...limited.problems.map((problem) => `channel ${String(index)}: ${problem}`));
    } else {
      notes.push(`channel ${String(index)} limited, fundamental ${limited.fundamental.toFixed(6)}, THD+N ${limited.thdPlusN.toFixed(1)} dB`);
    }
  });
  return notes.join("; ");
}

/**
 * Holds each channel of `wav` to silence over its first `silent` frames and, through a
 * protected output stage rendered in `limited` (null for a raw one), every sample to the
 * ceiling ({@link aboveCeiling}), adding its problems to `problems`; says what was held.
 */
function judgeUnmeasured(wav: Wav, silent: number, limited: RenderFormat | null, problems: string[]): string {
  for (let index = 0; index < wav.channels; index++) {
    const samples = channel(wav, index);
    const noise = unsilenced(samples, silent);
    if (noise !== null) {
      problems.push(`channel ${String(index)}: ${noise}`);
    }
    const above = limited === null ? null : aboveCeiling(samples, limited);
    if (above !== null) {
      problems.push(`channel ${String(index)}: ${above}`);
    }
  }
  return limited === null ? `unmeasured, silent over its first ${String(silent)} frames` : `unmeasured, silent over its first ${String(silent)} frames, every sample at or below the ceiling`;
}

/** Judges each channel of `wav` against its sine of `sines`, adding their problems to `problems`; says the largest sine error and the worst levels. */
function judgeSines(wav: Wav, sines: readonly Sine[], format: RenderFormat, problems: string[]): string {
  let largest = 0;
  const measured: Levels[] = [];
  sines.forEach((sine, index) => {
    const samples = channel(wav, index);
    const error = sineError(samples, wav.rate, sine);
    const bound = inputErrorBound(sine, wav.frames, format);
    largest = Math.max(largest, error);
    if (!(error <= bound)) {
      problems.push(`channel ${String(index)}: off the expected sine by ${error.toExponential(2)} (at most ${bound.toExponential(2)})`);
    }
    const quality = judgeQuality(samples, wav.rate, sine, format);
    if (quality.kind === "failed") {
      problems.push(...quality.problems.map((problem) => `channel ${String(index)}: ${problem}`));
    } else if (quality.kind === "measured") {
      measured.push(quality.levels);
    }
  });
  const combined = worst(measured);
  return `sine error ${largest.toExponential(2)}; ${combined === null ? `levels not measured: ${UNMEASURED}` : describe(combined)}`;
}

/**
 * The case and the render format a WAV file is named after (`<case>.<format>`, without
 * `.wav`), or null when its name ends with no render format.
 */
function wavName(key: string): { readonly name: string; readonly format: RenderFormat } | null {
  const format = RENDER_FORMATS.find((candidate) => key.endsWith(`.${candidate}`));
  return format === undefined ? null : { name: key.slice(0, -format.length - 1), format };
}

/**
 * The remedy of a case that lacks a piece: when only WAV files name it, those files, which no
 * export of the corpus writes, removed; else by the first piece it lacks: its case file restored
 * (or what names it removed); its expectations, written by hand, written or restored; a new
 * case's references written once its renders are reviewed.
 */
function missingRemedy(hasCase: boolean, hasExpectation: boolean, hasReferences: boolean, casePath: string, expectationsPath: string, commands: AudioCommands): string {
  if (!hasCase && !hasExpectation && !hasReferences) {
    return `not a case of the corpus: remove its WAV files, then export again (see: ${commands.export})`;
  }
  if (!hasCase) {
    return `restore the case file, or remove what names it (see: ${commands.restore(casePath)})`;
  }
  if (!hasExpectation) {
    return `write its expectations, or restore them (see: ${commands.restore(expectationsPath)})`;
  }
  return `a new case: review its renders, then write its references (see: ${commands.bless})`;
}

/**
 * Judges every case of the corpus, sorted by name, each in every render format: each line names
 * the case and, on a problem, its remedy.
 */
export function judge(corpus: Corpus): Verdict {
  const references = parseReferences(corpus.references);
  const expectations = parseExpectations(corpus.expectations);
  const lines = new Lines();
  const { commands } = corpus;
  const remedies: Readonly<Record<Problem["kind"], string>> = {
    stale: `export it again (see: ${commands.export})`,
    expected: `export it again; if this stays, make the case's expectations agree with it (see: ${commands.export})`,
    defect: notBlessed("engine"),
  };
  const expectationsPath = `${corpus.dir}/expectations.json`;
  const named = [...corpus.wavs.keys()].map((key) => ({ key, parsed: wavName(key) }));
  const names = [
    ...new Set([...corpus.cases.keys(), ...references.keys(), ...expectations.keys(), ...named.flatMap(({ parsed }) => (parsed === null ? [] : [parsed.name]))]),
  ].sort();
  for (const { key, parsed } of named) {
    if (parsed === null) {
      lines.fail(`${key}.wav`, `named after no render format (${RENDER_FORMATS.join(", ")})`, `no file the export writes: remove it, then export again (see: ${commands.export})`);
    }
  }
  for (const name of names) {
    const raw = corpus.cases.get(name);
    const hashes = references.get(name);
    const expectation = expectations.get(name);
    const casePath = `${corpus.dir}/cases/${name}.json`;
    const missing = [raw === undefined ? "case file" : undefined, hashes === undefined ? "reference hashes" : undefined, expectation === undefined ? "expectations" : undefined].filter(
      (piece) => piece !== undefined,
    );
    if (raw === undefined || hashes === undefined || expectation === undefined) {
      lines.fail(name, `missing ${missing.join(", ")}`, missingRemedy(raw !== undefined, expectation !== undefined, hashes !== undefined, casePath, expectationsPath, commands));
      continue;
    }
    let joined;
    let declared;
    try {
      declared = parseCase(raw, name);
      joined = join(declared, expectation);
    } catch (error) {
      if (error instanceof InputError) {
        lines.fail(name, error.message, `fix the case file as conformance/README.md specifies, or restore it (see: ${commands.restore(casePath)})`);
        continue;
      }
      throw error;
    }
    if (typeof joined === "string") {
      lines.fail(name, `invalid conformance input: ${joined}`, `make the case and its expectations agree, or restore both (see: ${commands.restore(casePath, expectationsPath)})`);
      continue;
    }
    for (const [format, reference] of hashes) {
      const bytes = corpus.wavs.get(`${name}.${format}`);
      if (bytes === undefined) {
        lines.fail(`${name} ${format}`, "missing WAV file", `export it (see: ${commands.export})`);
        continue;
      }
      const judgement = judgeRender(declared, expectation, joined, { format, bytes, reference });
      if ("ok" in judgement) {
        lines.ok(`${name} ${format}`, judgement.ok);
      } else {
        judgement.problems.forEach(({ text, kind }) => {
          lines.fail(`${name} ${format}`, text, remedies[kind]);
        });
      }
    }
  }
  return lines.verdict(`restore the corpus (see: ${commands.restore(corpus.dir)})`);
}
