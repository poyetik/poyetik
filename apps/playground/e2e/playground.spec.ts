import { readFileSync } from "node:fs";
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Locator, type Page, type PlaywrightWorkerOptions } from "@playwright/test";
import { unemulated } from "@poyetik/config/playwright";
import { PageModule } from "@poyetik/web-page/page";
import { CSP } from "../csp.ts";
import { type SquareNow, clockSamples, recordRepaints, squareNow as readSquare } from "./audio-clock.ts";
import { displayCorpus } from "@poyetik/visual-wasm/testing/display-corpus";
import { engineFunctions, FREE_ADDRESS, FREE_END, handMadeBytes } from "@poyetik/audio-wasm/testing/hand-made";
import { encodeOnGpu } from "./display-encoding.ts";
import { BUFFER, BYTES, DISPLAY_BINDINGS, ERROR_FILTERS, WORKGROUPS, displayGroups, displayParams } from "../src/gpu-square.ts";
import { keepGpuCanvases } from "./gpu-canvas.ts";
import { BUTTON_LABELS, FAILURE_DETAILS as SOUND_DETAILS, REFUSED, REPLACED } from "../src/App.tsx";
import { dashMeans, STOPPED_ANNOUNCED, STOPPED_LOGGED, stoppedMessage } from "../src/Oscilloscope.tsx";
import { explain } from "../src/player.ts";
import { MAX_FREQUENCY_RATIO } from "../src/scope.ts";
import { COARSE_CLOCK_FROM, RENDER_QUANTUM, audioTime, frameAt } from "../src/audio-clock.ts";
import { FADE, GAIN, SQUARE } from "../src/settings.ts";
import { fallOn, levelAt, riseOn, type Rise } from "../src/fade.ts";
import { CAUSE, DRAWN_BY, FAILED, FAILURE_DETAILS as SQUARE_DETAILS, LOGGED, SWEEPING, NAMES, REMEDY, STILL, UNPLAYABLE } from "../src/Square.tsx";
import { LOCALES, SAMPLE_RATES, TIME_ZONES } from "../test/matrix.ts";
import { LIVE_REGIONS } from "../test/live-regions.ts";
import { expectedSineFrequency } from "../test/sine-frequency.ts";
import { MAX_REPLACED_COUNT, REPLACED_REPORT_SECONDS } from "@poyetik/audio-wasm/web";

/**
 * Makes every AudioContext of the page reachable by {@link suspendAudio}, counted by
 * {@link contexts}, and run at `rate` when given, as on a device that imposes it.
 */
async function trackAudio(page: Page, rate?: number): Promise<void> {
  await page.addInitScript(
    ({ forced }: { forced: number | null }) => {
      const Native = window.AudioContext;
      window.AudioContext = class extends Native {
        constructor(options?: AudioContextOptions) {
          super(forced === null ? options : { ...options, sampleRate: forced });
          Reflect.set(window, "audio", this);
          const created: unknown = Reflect.get(window, "contexts");
          Reflect.set(window, "contexts", typeof created === "number" ? created + 1 : 1);
        }
      };
    },
    { forced: rate ?? null },
  );
}

/** How many AudioContexts the page created since it loaded; needs {@link trackAudio}. */
async function contexts(page: Page): Promise<unknown> {
  return page.evaluate((): unknown => Reflect.get(window, "contexts") ?? 0);
}

/** Suspends the last AudioContext of the page, as the browser does for a phone call or another tab. */
async function suspendAudio(page: Page): Promise<void> {
  await page.evaluate(async () => {
    const audio: unknown = Reflect.get(window, "audio");
    if (!(audio instanceof AudioContext)) {
      throw new Error("no AudioContext: call trackAudio before loading the page");
    }
    await audio.suspend();
  });
}

/**
 * Moves the keyboard focus to `target` from the start of the page, by pressing Tab as a
 * keyboard user would: the target must be in the Tab order (a programmatic focus would
 * reach any element). On WebKit, Tab skips buttons unless the user enables it, like Safari:
 * there Option+Tab moves to every control.
 */
async function tabTo(page: Page, target: Locator, browserName: string): Promise<void> {
  const key = browserName === "webkit" ? "Alt+Tab" : "Tab";
  for (let presses = 0; presses < 5 && !(await target.evaluate((element) => element === document.activeElement)); presses += 1) {
    await page.keyboard.press(key);
  }
  await expect(target).toBeFocused();
}

/**
 * The red, green and blue channels (0 to 255) of an opaque computed CSS color, `rgb(…)` or
 * `rgba(…, 1)`.
 * @throws {Error} naming the color, for any other: a translucent color, whose contrast depends
 * on what shows through it, which this reading cannot know.
 */
function channels(color: string): [number, number, number] {
  const match = /^(?:rgb\((\d+), (\d+), (\d+)\)|rgba\((\d+), (\d+), (\d+), 1\))$/u.exec(color);
  if (match === null) {
    throw new Error(`not an opaque rgb color: ${color}`);
  }
  if (match[1] === undefined) {
    return [Number(match[4]), Number(match[5]), Number(match[6])];
  }
  return [Number(match[1]), Number(match[2]), Number(match[3])];
}

test("reads only an opaque color for a contrast", () => {
  expect([channels("rgb(1, 2, 3)"), channels("rgba(4, 5, 6, 1)")]).toStrictEqual([
    [1, 2, 3],
    [4, 5, 6],
  ]);
  for (const color of ["rgba(1, 2, 3, 0.5)", "rgba(1, 2, 3, 0)", "rgb(1, 2, 3) ", "rgb(1, 2)", "color(srgb 1 0 0)"]) {
    expect(() => channels(color)).toThrow(new Error(`not an opaque rgb color: ${color}`));
  }
});

/** The contrast ratio of two colors, by the WCAG 2 formula (1 to 21). */
function contrast(first: string, second: string): number {
  const luminance = (color: string): number => {
    const [red, green, blue] = channels(color).map((channel) => {
      const linear = channel / 255;
      return linear <= 0.040_45 ? linear / 12.92 : ((linear + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * (red ?? 0) + 0.7152 * (green ?? 0) + 0.0722 * (blue ?? 0);
  };
  const [light, dark] = [luminance(first), luminance(second)].sort((left, right) => right - left);
  return ((light ?? 0) + 0.05) / ((dark ?? 0) + 0.05);
}

/** Errors of the page during the current test: uncaught errors, console errors, failed requests. */
let errors: string[] = [];

/**
 * The stack of each uncaught error of the current test, shown when it fails: the browser's
 * message alone does not say which call threw (finding W-1 of the seventh deep review of
 * visual block 2 (#34), a WebKit "The provided value is non-finite" seen twice under load).
 */
let stacks: string[] = [];

// Every error fails the test: nothing may go wrong silently, in the page, the worklet or
// the network (a missing favicon included). A test expecting a failure says which.
/** The errors the current test expects (its deliberate failure), left out of the check; undefined expects none. */
let expected: RegExp | undefined;
test.beforeEach(async ({ page }) => {
  // What the GPU draws is read in the task that draws it: see gpu-canvas.ts.
  await page.addInitScript(keepGpuCanvases);
  // The audio clock each repaint saw, which the square's image is held to: see audio-clock.ts.
  await page.addInitScript(recordRepaints);
  errors = [];
  stacks = [];
  expected = undefined;
  page.on("pageerror", (error) => {
    errors.push(`page error: ${error.message}`);
    stacks.push(error.stack ?? `${error.message} (no stack)`);
  });
  page.on("console", (message) => {
    if (message.type() === "error") {
      errors.push(`console error: ${message.text()}`);
    }
  });
  page.on("response", (response) => {
    if (response.status() >= 400) {
      errors.push(`HTTP ${String(response.status())}: ${response.url()}`);
    }
  });
});

test.afterEach(() => {
  expect(errors.filter((error) => !(expected?.test(error) ?? false)), stacks.join("\n")).toStrictEqual([]);
});

/**
 * The start of the note the page shows when the browser's audio thread flushes subnormals,
 * written here: Firefox on x86_64 does, every other browser and every browser on aarch64
 * keeps IEEE arithmetic (spec/engine-design.md, decision 11).
 */
const FLUSHING = /^This browser rounds the smallest numbers to zero while it plays/;

/**
 * The playground plays through the limiter of the protected output stage at its default
 * ceiling, -1 dBTP (spec/engine-design.md, decision 12): the amplitude its sine is limited
 * to, computed here apart from the engine. No sample of it is above.
 */
const CEILING = 10 ** (-1 / 20);

/**
 * The ceiling as the limiter holds it in binary32, the format the page renders in: its
 * amplitude rounded toward zero (spec/measurements.md, "The ceiling, with no slack"), every
 * sample at or below it exactly.
 */
const CEILING_32 = towardZero32(CEILING);

/** `value`, a positive finite number, rounded toward zero to binary32: the nearest, or the binary32 just below it when the nearest is above. */
function towardZero32(value: number): number {
  const bits = new Uint32Array(1);
  const nearest = new Float32Array(bits.buffer);
  nearest[0] = value;
  const [rounded = Number.NaN] = nearest;
  if (rounded > value) {
    const [word = 0] = bits;
    bits[0] = word - 1;
  }
  const [result = Number.NaN] = nearest;
  return result;
}

/** The frequency of the sine the page plays, in hertz, as the conformance expectations state it. */
const SINE_FREQUENCY = expectedSineFrequency();

/** The readout of {@link SINE_FREQUENCY}, to a tenth of a hertz. */
const SINE_HERTZ = `${SINE_FREQUENCY.toFixed(1)} Hz`;

/**
 * The largest shortfall of the sample peak below the ceiling measured at every rate of the
 * test matrix, as a fraction of the ceiling (2026-11-15, spec/measurements.md, "A period
 * longer than the window").
 */
const SHORTFALL = 0.0094;

/**
 * The lowest sample peak allowed, as a fraction of the ceiling: a period of the sine is
 * longer than the limiter's default window, where no bound is derived yet
 * (roadmap #24 step 112), so the allowance is twice the shortfall measured, unrounded.
 */
const LOWEST_PEAK = 1 - 2 * SHORTFALL;

/** How many repaints in a row the limited sine's peak is held under the ceiling, once it reached the lowest peak allowed. */
const REPAINTS = 30;

/**
 * Waits until the page shows the sample peak of the limited sine at the lowest peak allowed
 * at least, then holds it at or under the ceiling at each of {@link REPAINTS} repaints in a row:
 * its exact linear value (the oscilloscope canvas's `data-peak`), never the shown level, whose
 * tenth of a decibel would let a peak 0.05 dB above the ceiling pass, and never one read alone,
 * which a history still filling or a repaint without the overshoot would let pass; and that
 * level shown in its form.
 */
async function expectLimitedPeak(page: Page): Promise<void> {
  const canvas = page.getByRole("img", { name: "Waveform of the engine output" });
  // Not a number until the page measured a peak, so that the poll waits for it.
  const peak = async (): Promise<number> => Number((await canvas.getAttribute("data-peak")) ?? Number.NaN);
  await expect.poll(peak).toBeGreaterThanOrEqual(LOWEST_PEAK * CEILING);
  // Read at each of the next repaints, the page's own repaint writing the attribute first.
  const peaks = await canvas.evaluate(
    (element, repaints) =>
      new Promise<number[]>((resolve) => {
        const seen: number[] = [];
        const read = (): void => {
          seen.push(Number(element.getAttribute("data-peak") ?? Number.NaN));
          if (seen.length === repaints) {
            resolve(seen);
          } else {
            requestAnimationFrame(read);
          }
        };
        requestAnimationFrame(read);
      }),
    REPAINTS,
  );
  expect([peaks.length, peaks.filter((value) => !(value <= CEILING_32))]).toStrictEqual([REPAINTS, []]);
  await expect(page.getByTestId("peak")).toHaveText(/^-\d+\.\d dBFS$/u);
}

/** The color `value` (a CSS color or variable) computes to on `page`, as getComputedStyle writes colors. */
async function computedColor(page: Page, value: string): Promise<string> {
  return page.evaluate((color) => {
    const probe = document.createElement("i");
    probe.style.color = color;
    document.body.append(probe);
    const computed = getComputedStyle(probe).color;
    probe.remove();
    return computed;
  }, value);
}

/** Whether `browserName` flushes subnormals on its audio thread on the machine running the tests, as measured. */
const flushesSubnormals = (browserName: string): boolean => browserName === "firefox" && process.arch === "x64";

test(`plays the ${String(SINE_FREQUENCY)} Hz sine of the engine and shows it live, saying when the browser flushes subnormals`, async ({ page, browserName }) => {
  await page.goto("./?muted");
  await expect(page).toHaveTitle("Playground · Poyetik");
  await expect(page.getByRole("status")).toHaveText("Stopped");
  await expect(page.getByTestId("frequency")).toHaveText("—");
  await expect(page.getByText(dashMeans("stopped", false))).toBeVisible();
  // The canvas is described by the readout and by what its dashes mean.
  await expect(page.getByRole("img", { name: "Waveform of the engine output" })).toHaveAccessibleDescription(`Frequency — Sample peak (engine output) — Sample rate — ${dashMeans("stopped", false)}`);

  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  await expect(page.getByTestId("frequency")).toHaveText(SINE_HERTZ);
  await expectLimitedPeak(page);
  await expect(page.getByTestId("rate")).toHaveText(/^\d+ Hz$/);
  await expect(page.getByText(FLUSHING)).toHaveCount(flushesSubnormals(browserName) ? 1 : 0);

  await page.getByRole("button", { name: "Stop" }).click();
  await expect(page.getByRole("status")).toHaveText("Stopped");
  await expect(page.getByTestId("frequency")).toHaveText("—");

  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByTestId("frequency")).toHaveText(SINE_HERTZ);
});

test("draws the limited waveform on the oscilloscope: its height, full width", async ({ page }) => {
  await page.goto("./?muted");
  const canvas = page.getByRole("img", { name: "Waveform of the engine output" });
  /** The extent of the pixels in the trace color, as fractions of the canvas size. */
  const extent = (): Promise<{ top: number; bottom: number; columns: number }> =>
    canvas.evaluate((element) => {
      if (!(element instanceof HTMLCanvasElement)) {
        throw new Error("not a canvas");
      }
      const { width, height } = element;
      const { data } = element.getContext("2d")?.getImageData(0, 0, width, height) ?? { data: [] };
      let top = height;
      let bottom = -1;
      const columns = new Set<number>();
      for (let index = 0; index < data.length; index += 4) {
        // The trace color, #4fd1a5: green dominant, unlike the grid and the background.
        if ((data[index + 1] ?? 0) > 150 && (data[index] ?? 0) < 120) {
          const pixel = index / 4;
          const row = Math.floor(pixel / width);
          top = Math.min(top, row);
          bottom = Math.max(bottom, row);
          columns.add(pixel % width);
        }
      }
      return { top: top / height, bottom: (bottom + 1) / height, columns: columns.size / width };
    });
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByTestId("frequency")).toHaveText(SINE_HERTZ);
  // A full-scale sine reaches ±0.9 of the half height; the limited sine, ±0.9 times its
  // peak, at least the lowest allowed: from 0.5 - 0.45 p to 0.5 + 0.45 p of the height,
  // within 2% of it for the drawing. The trace spans the width but for the sub-sample shift
  // at the left edge (at most 1%).
  const reach = 0.45 * LOWEST_PEAK * CEILING;
  await expect
    .poll(async () => {
      const { top, bottom, columns } = await extent();
      return top <= 0.5 - reach + 0.02 && bottom >= 0.5 + reach - 0.02 && columns >= 0.98;
    })
    .toBe(true);
});

test("is accessible", async ({ page }) => {
  await page.goto("./?muted");
  // Audited once the square is drawn, not while it loads.
  await expect(page.getByTestId("drawn-by")).toBeVisible();
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
});

test("measures contrast by the WCAG formula", () => {
  expect(contrast("rgb(0, 0, 0)", "rgb(255, 255, 255)")).toBeCloseTo(21, 10);
  expect(contrast("rgb(255, 255, 255)", "rgba(0, 0, 0, 1)")).toBeCloseTo(21, 10);
  expect(contrast("rgb(118, 118, 118)", "rgb(255, 255, 255)")).toBeCloseTo(4.54, 2);
});

test("plays and stops from the keyboard, the button keeping a visible focus", async ({ page, browserName }) => {
  await page.goto("./?muted");
  const button = page.getByRole("button");
  await tabTo(page, button, browserName);
  // The focus ring: solid, at least 2 CSS pixels, at least 3:1 against the page (WCAG 2.4.7, 1.4.11).
  const ring = await button.evaluate((element) => {
    const style = getComputedStyle(element);
    return { style: style.outlineStyle, width: style.outlineWidth, color: style.outlineColor, page: getComputedStyle(document.documentElement).backgroundColor };
  });
  expect(ring.style).toBe("solid");
  expect(Number.parseFloat(ring.width)).toBeGreaterThanOrEqual(2);
  expect(contrast(ring.color, ring.page)).toBeGreaterThanOrEqual(3);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status")).toHaveText("Playing");
  await expect(button).toBeFocused();
  await expect(button).toHaveAccessibleName("Stop");
  await page.keyboard.press("Space");
  await expect(page.getByRole("status")).toHaveText("Stopped");
  await expect(button).toBeFocused();
});

/** A control a keyboard user reached by Tab: what it is, and its focus ring. */
interface Reached {
  /** Its tag and text, as {@link focusables} names it. */
  readonly name: string;
  /** The outline's style. */
  readonly style: string;
  /** The outline's width, in CSS pixels. */
  readonly width: number;
  /** The outline's contrast against the page (WCAG 2), 1 to 21. */
  readonly contrast: number;
}

/** The most Tab presses {@link tabThrough} takes: more than twice any page's controls, so that it wraps once, then stops. */
const MOST_PRESSES = 24;

/** Every control of the page in the Tab order, by tag and text, in the order of the document: what {@link tabThrough} must reach. */
async function focusables(page: Page): Promise<string[]> {
  return page.evaluate(() =>
    [...document.querySelectorAll("a[href], button, input, select, textarea, summary, [tabindex]")]
      .filter((element) => element instanceof HTMLElement && element.tabIndex >= 0 && element.getClientRects().length > 0)
      .map((element) => `${element.tagName.toLowerCase()} ${element.textContent}`),
  );
}

/**
 * Presses Tab as a keyboard user does (Option+Tab on WebKit, as {@link tabTo}) until every
 * control has had the focus, from no focused element, wrapping past the end; at each
 * control, its focus ring; at each summary, Enter, which must open its disclosure. Fails
 * when a control is never reached within {@link MOST_PRESSES}.
 */
async function tabThrough(page: Page, browserName: string): Promise<Reached[]> {
  const key = browserName === "webkit" ? "Alt+Tab" : "Tab";
  const controls = await focusables(page);
  const reached = new Map<string, Reached>();
  // A control the mouse focused is no keyboard focus, so shows no ring (`:focus-visible`):
  // Linux's WebKit gives a clicked button the focus, which Tab cannot hand to the browser's
  // chrome under automation, so it would come back to that button unchanged (CI,
  // 2026-11-24): the focus starts on the page itself (focusable by script only, never by
  // Tab), so that every control is reached by a keyboard focus move. A blur would not do:
  // Firefox then leaves the page, and Tab goes to its own chrome.
  await page.evaluate(() => {
    document.body.tabIndex = -1;
    document.body.focus();
  });
  for (let presses = 0; presses < MOST_PRESSES && reached.size < controls.length; presses += 1) {
    await page.keyboard.press(key);
    const now = await page.evaluate(() => {
      const element = document.activeElement;
      if (!(element instanceof HTMLElement) || element === document.body) {
        return null;
      }
      const style = getComputedStyle(element);
      return { name: `${element.tagName.toLowerCase()} ${element.textContent}`, summary: element.tagName === "SUMMARY", style: style.outlineStyle, width: style.outlineWidth, color: style.outlineColor, page: getComputedStyle(document.documentElement).backgroundColor };
    });
    if (now !== null && !reached.has(now.name)) {
      reached.set(now.name, { name: now.name, style: now.style, width: Number.parseFloat(now.width), contrast: contrast(now.color, now.page) });
      if (now.summary) {
        await page.keyboard.press("Enter");
        expect(await page.evaluate(() => document.activeElement?.parentElement instanceof HTMLDetailsElement && document.activeElement.parentElement.open), `${now.name}: opened by Enter`).toBe(true);
      }
    }
  }
  await page.evaluate(() => {
    document.body.removeAttribute("tabindex");
  });
  expect([...reached.keys()].sort(), "every control reached by Tab").toStrictEqual([...controls].sort());
  return [...reached.values()];
}

/**
 * The law of every state of the page, at its narrowest width (320 px): every control is
 * reached by Tab and shows a focus ring (solid, at least 2 CSS pixels, at least 3:1 against
 * the page: WCAG 2.4.7, 1.4.11), every disclosure opens by Enter, and once all are open the
 * page does not scroll sideways (WCAG 1.4.10) and axe finds nothing in it, so that every
 * disclosure is audited open. Call it at 320 px, in the state to check;
 * `controls` is how many it must find, so that a state that lost its disclosures fails.
 */
async function holdsTheKeyboardLaw(page: Page, browserName: string, controls: number): Promise<void> {
  expect(page.viewportSize()?.width, "at the narrowest width").toBe(320);
  const reached = await tabThrough(page, browserName);
  expect(reached, "the controls of this state").toHaveLength(controls);
  for (const ring of reached) {
    expect([ring.style, ring.width >= 2, ring.contrast >= 3], `${ring.name}: its focus ring`).toStrictEqual(["solid", true, true]);
  }
  for (const summary of await page.locator("details:not([open]) > summary").all()) {
    await summary.click();
  }
  expect(await page.locator("details:not([open])").count(), "every disclosure open").toBe(0);
  // What lets a detail without a space wrap, asserted where it is computed, not only by its effect.
  const wraps = await page.locator("details code").evaluateAll((codes) => codes.map((code) => getComputedStyle(code).overflowWrap));
  expect(wraps.filter((wrap) => wrap !== "anywhere"), "every detail wraps anywhere").toStrictEqual([]);
  const widths = await page.evaluate(() => [document.documentElement.scrollWidth, document.documentElement.clientWidth]);
  expect(widths[0], `no sideways scrolling: ${widths.join(" for ")}`).toBeLessThanOrEqual(widths[1] ?? 0);
  expect((await new AxeBuilder({ page }).analyze()).violations, "every disclosure open").toStrictEqual([]);
}

/** A WebGPU whose adapter refuses its device: the square drawn on the CPU, saying why. Run before the page's scripts. */
function refusingGpu(): void {
  Object.defineProperty(navigator, "gpu", {
    configurable: true,
    value: { requestAdapter: () => Promise.resolve({ requestDevice: () => Promise.reject(new Error("refused by the test")) }) },
  });
}

/** The length of the reasons {@link refusingUnbreakably}, {@link refusingStrokes} and {@link refusingSound} give: 120 characters without a space, wider than a line of details at 320 px in any monospace font. */
const UNBREAKABLE = 120;

/**
 * A WebGPU whose adapter refuses its device with a reason of {@link UNBREAKABLE} characters
 * and no space, the widest content a detail shows (a long URL, an error with no space). Run
 * before the page's scripts, so the length is written in it: it is serialized, nothing of
 * this module reaches it.
 */
function refusingUnbreakably(): void {
  Object.defineProperty(navigator, "gpu", {
    configurable: true,
    value: { requestAdapter: () => Promise.resolve({ requestDevice: () => Promise.reject(new Error("https://gpu.invalid/".padEnd(120, "x"))) }) },
  });
}

/**
 * A 2D canvas whose strokes throw an error of {@link UNBREAKABLE} characters and no space:
 * the oscilloscope's first drawing fails, and it shows that it stopped, with that detail. Run
 * before the page's scripts, so the length is written in it.
 */
function refusingStrokes(): void {
  CanvasRenderingContext2D.prototype.stroke = () => {
    throw new Error("https://scope.invalid/".padEnd(120, "x"));
  };
}

/**
 * An audio device refused with a reason of {@link UNBREAKABLE} characters and no space, the
 * widest content the sound's details show. Run before the page's scripts, so the length is
 * written in it: it is serialized, nothing of this module reaches it.
 */
function refusingSound(): void {
  Reflect.set(
    window,
    "AudioContext",
    function refused(): never {
      throw new Error("https://audio.invalid/".padEnd(120, "x"));
    },
  );
}

/**
 * The states the keyboard law is held in, each with its controls: the page as it opens; the
 * sound playing; the sound stopped after its engine replaced samples, the notice saying the
 * widest count it can, the saturated one; the sound and the square failed (every module refused), each with its
 * details; the sound failed and the square on the CPU, saying why not on the GPU; the same
 * with the widest detail, a reason without a space; the sound failed with such a detail; a
 * browser that cannot play. A `Record`,
 * so that each is named.
 */
const KEYBOARD_STATES: Readonly<Record<"opened" | "playing" | "the widest count" | "both failed" | "why not the GPU" | "an unbreakable detail" | "an unbreakable sound detail" | "the oscilloscope stopped" | "unsupported", { readonly controls: number; readonly expected?: RegExp; readonly reach: (page: Page) => Promise<void> }>> = {
  opened: {
    controls: 1,
    reach: async (page) => {
      await page.goto("./?muted");
      await expect(page.getByTestId("drawn-by")).toBeVisible();
    },
  },
  playing: {
    controls: 1,
    reach: async (page) => {
      await page.goto("./?muted");
      await page.getByRole("button", { name: "Start" }).click();
      await expect(page.getByRole("status")).toHaveText("Playing");
    },
  },
  "the widest count": {
    controls: 1,
    reach: async (page) => {
      await page.route("**/engine-128*.wasm", (route) => route.fulfill({ status: 200, contentType: "application/wasm", body: replacingEngine(1, OUTPUTS, "saturated") }));
      await trackAudio(page);
      await page.goto("./?muted");
      await page.getByRole("button", { name: "Start" }).click();
      await firstReport(page);
      await page.getByRole("button", { name: "Stop" }).click();
      await expect(page.getByRole("status")).toHaveText("Stopped");
      await expect(page.getByTestId("replaced").locator("xpath=following-sibling::*[1]")).toHaveText(noticePattern("At least", "4,294,967,295", "; the engine counts no further\\."));
    },
  },
  "both failed": {
    controls: 3,
    expected: new RegExp(`\\.wasm|status of 404|^console error: ${LOGGED}`, "u"),
    reach: async (page) => {
      await page.route("**/*.wasm", (route) => route.fulfill({ status: 404, body: "" }));
      await page.goto("./?muted");
      await expect(page.getByTestId("square-failure")).toHaveText(`${FAILED} ${REMEDY[CAUSE.download]}`);
      await page.getByRole("button", { name: "Start" }).click();
      await expect(page.getByRole("status")).toHaveText("Failed");
    },
  },
  "why not the GPU": {
    controls: 3,
    expected: /engine-128[^/]*\.wasm|status of 404/u,
    reach: async (page) => {
      await page.addInitScript(refusingGpu);
      await page.route(/\/engine-128[^/]*\.wasm$/u, (route) => route.fulfill({ status: 404, body: "" }));
      await page.goto("./?muted");
      await expect(page.getByTestId("why-not-gpu")).toBeVisible();
      await page.getByRole("button", { name: "Start" }).click();
      await expect(page.getByRole("status")).toHaveText("Failed");
    },
  },
  "an unbreakable detail": {
    controls: 2,
    reach: async (page) => {
      await page.addInitScript(refusingUnbreakably);
      await page.goto("./?muted");
      const reason = await page.getByTestId("why-not-gpu").locator("code").textContent();
      expect(reason, "the reason, its part without a space as long as given").toBe(`the device was refused: Error: ${"https://gpu.invalid/".padEnd(UNBREAKABLE, "x")}`);
    },
  },
  "an unbreakable sound detail": {
    controls: 2,
    reach: async (page) => {
      await page.addInitScript(refusingSound);
      await page.goto("./?muted");
      await expect(page.getByTestId("drawn-by")).toBeVisible();
      await page.getByRole("button", { name: "Start" }).click();
      await expect(page.getByRole("status")).toHaveText("Failed");
      await expect(page.getByRole("alert")).toHaveText(explain("device"));
      const reason = await page.getByRole("group").filter({ has: page.locator("summary", { hasText: SOUND_DETAILS }) }).locator("code").textContent();
      expect(reason, "the reason, its part without a space as long as given").toBe(`Error: ${"https://audio.invalid/".padEnd(UNBREAKABLE, "x")}`);
    },
  },
  "the oscilloscope stopped": {
    controls: 2,
    expected: new RegExp(`^console error: ${STOPPED_LOGGED}`, "u"),
    reach: async (page) => {
      await page.addInitScript(refusingStrokes);
      await page.goto("./?muted");
      const stopped = page.getByTestId("scope-stopped");
      await expect(stopped).toHaveText(stoppedMessage("stopped"));
      // Said in the page's color for failures, in a live region, and the dashes explained by the stop.
      await expect(stopped).toHaveCSS("color", "rgb(255, 138, 138)");
      await expect(page.getByTestId("scope-status")).toHaveAttribute("aria-live", "polite");
      await expect(page.getByTestId("scope-status")).toHaveText(STOPPED_ANNOUNCED);
      await expect(page.getByText(dashMeans("stopped", true))).toBeVisible();
      const reason = await page.getByTestId("scope-stopped").locator("xpath=following-sibling::details[1]").locator("code").textContent();
      expect(reason, "the reason, its part without a space as long as given").toBe(`Error: ${"https://scope.invalid/".padEnd(UNBREAKABLE, "x")}`);
    },
  },
  unsupported: {
    controls: 1,
    reach: async (page) => {
      await page.addInitScript(() => {
        Reflect.deleteProperty(window, "AudioWorkletNode");
      });
      await page.goto("./?muted");
      await expect(page.getByRole("status")).toHaveText("Not supported");
      await expect(page.getByTestId("drawn-by")).toBeVisible();
    },
  },
};

for (const [state, { controls, expected: failures, reach }] of Object.entries(KEYBOARD_STATES)) {
  test(`reaches every control by keyboard with a visible focus, and opens every disclosure at 320 px without scrolling sideways: ${state}`, async ({ page, browserName }) => {
    expected = failures;
    await page.setViewportSize({ width: 320, height: 640 });
    await reach(page);
    await holdsTheKeyboardLaw(page, browserName, controls);
  });
}

test("ignores the second click of a double-click: after Stop, the tone stays stopped", async ({ page }) => {
  await trackAudio(page);
  // What the page saw: the detail of every click, so that the double-click is proven sent.
  await page.addInitScript(() => {
    const details: number[] = [];
    Reflect.set(window, "clicks", details);
    document.addEventListener("click", (event) => details.push(event.detail), true);
  });
  await page.goto("./?muted");
  const button = page.getByRole("button");
  const status = page.getByRole("status");
  await button.click();
  await expect(status).toHaveText("Playing");
  await button.click();
  await expect(status).toHaveText("Stopped");
  expect(await contexts(page)).toBe(1);
  // The second click of a double-click on Stop, now that it says Start.
  const box = await button.boundingBox();
  await page.mouse.move((box?.x ?? 0) + (box?.width ?? 0) / 2, (box?.y ?? 0) + (box?.height ?? 0) / 2);
  await page.mouse.down({ clickCount: 2 });
  await page.mouse.up({ clickCount: 2 });
  expect(await page.evaluate((): unknown => Reflect.get(window, "clicks"))).toStrictEqual([1, 1, 2]);
  // Control: a plain click starts, with one new context. Had the double-click started
  // the tone, this click would have cancelled it, and two contexts would have been made.
  await button.click();
  await expect(status).toHaveText("Playing");
  expect(await contexts(page)).toBe(2);
});

test("ignores Enter held down: the key repeat does not cancel the start", async ({ page }) => {
  // What the page saw: whether each Enter was a repeat, so that the repeat is proven sent.
  await page.addInitScript(() => {
    const repeats: boolean[] = [];
    Reflect.set(window, "repeats", repeats);
    document.addEventListener("keydown", (event) => repeats.push(event.repeat), true);
  });
  // The engine is held until released: the start stays in progress, the button says Cancel.
  let release = (): void => undefined;
  const loaded = new Promise<undefined>((resolve) => {
    release = () => {
      resolve(undefined);
    };
  });
  await page.route("**/*.wasm", async (route) => {
    await loaded;
    await route.continue();
  });
  await page.goto("./?muted");
  const button = page.getByRole("button");
  await button.focus();
  await page.keyboard.down("Enter");
  await expect(button).toHaveAccessibleName("Cancel");
  await page.keyboard.down("Enter");
  await page.keyboard.up("Enter");
  expect(await page.evaluate((): unknown => Reflect.get(window, "repeats"))).toStrictEqual([false, true]);
  // Had the repeat activated Cancel, the start would be over and could never play.
  release();
  await expect(page.getByRole("status")).toHaveText("Playing");
  // Control: Enter pressed again (no repeat) does activate the button.
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status")).toHaveText("Stopped");
});

test("is accessible when the browser pauses the audio, and resumes", async ({ page }) => {
  await trackAudio(page);
  await page.goto("./?muted");
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  await suspendAudio(page);
  await expect(page.getByRole("status")).toHaveText("Paused by the browser");
  await expect(page.getByTestId("frequency")).toHaveText("—");
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
  await page.getByRole("button", { name: "Resume" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  await expect(page.getByTestId("frequency")).toHaveText(SINE_HERTZ);
});

test("is accessible while starting, the engine still loading", async ({ page }) => {
  // The engine is held until axe has run: the start stays in progress.
  let release = (): void => undefined;
  const loaded = new Promise<undefined>((resolve) => {
    release = () => {
      resolve(undefined);
    };
  });
  await page.route("**/*.wasm", async (route) => {
    await loaded;
    await route.continue();
  });
  await page.goto("./?muted");
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Starting…");
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
  await expect(page.getByRole("status")).toHaveText("Starting…");
  release();
  await expect(page.getByRole("status")).toHaveText("Playing");
});

test("explains, accessibly, that a browser without AudioWorklet cannot play", async ({ page, isMobile }) => {
  await page.addInitScript(() => {
    Reflect.deleteProperty(window, "AudioWorkletNode");
  });
  await page.goto("./?muted");
  // The emulation took effect: the page has no AudioWorkletNode.
  expect(await page.evaluate(() => "AudioWorkletNode" in window)).toBe(false);
  await expect(page.getByRole("status")).toHaveText("Not supported");
  await expect(page.getByRole("alert")).toHaveText(explain("audio-worklet"));
  // The square says it stays still, never a sweep this browser cannot show.
  await expect(page.getByRole("img", { name: NAMES.still, exact: true })).toHaveAccessibleDescription(UNPLAYABLE);
  const button = page.getByRole("button", { name: "Start" });
  await expect(button).toHaveAttribute("aria-disabled", "true");
  await expect(button).toHaveAttribute("aria-describedby", "player-alert");
  // Nothing to wait for and nothing to answer: the pointer says it never acts, and a hover
  // (where a pointer hovers) or a tap (on a touch screen) leaves the button as it was. Only
  // the hover can light it: the rule applies where a pointer hovers alone (a cheat lighting
  // a button that cannot act, `:not([aria-disabled="true"])` dropped, fails here in
  // chromium, firefox and webkit, recorded 2026-12-19; the phone has no hover to light it).
  await expect(button).toHaveCSS("cursor", "not-allowed");
  await expect(button).toHaveCSS("border-color", await computedColor(page, "var(--border)"));
  if (isMobile) {
    // At the button's center: `tap` waits for a button that can act, which this one is not.
    const box = await button.boundingBox();
    await page.touchscreen.tap((box?.x ?? 0) + (box?.width ?? 0) / 2, (box?.y ?? 0) + (box?.height ?? 0) / 2);
  } else {
    await button.hover();
  }
  // The control: the button is hovered, the tap reported as one, so that an unlit border shows the rule.
  expect(await button.evaluate((element) => element.matches(":hover"))).toBe(true);
  await expect(button).toHaveCSS("border-color", await computedColor(page, "var(--border)"));
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
});

test("lights a button that can act under a hovering pointer, never on a touch screen", async ({ page, isMobile }) => {
  await page.goto("./?muted");
  // The emulation took effect: a phone has no hovering pointer, a desktop has one.
  expect(await page.evaluate(() => matchMedia("(hover: hover)").matches)).toBe(!isMobile);
  const button = page.getByRole("button", { name: "Start" });
  await expect(button).not.toHaveAttribute("aria-disabled", "true");
  await expect(button).toHaveCSS("cursor", "pointer");
  const border = await computedColor(page, "var(--border)");
  const accent = await computedColor(page, "var(--accent)");
  // The control: the two colors differ, so the hover's effect shows.
  expect(accent).not.toBe(border);
  await expect(button).toHaveCSS("border-color", border);
  if (!isMobile) {
    await button.hover();
    await expect(button).toHaveCSS("border-color", accent);
    return;
  }
  // A touch screen reports its last tap as a hover: tapped to play, then to stop, the button
  // is left unlit (a cheat lighting it wherever a pointer hovers, `@media (hover: hover)`
  // dropped, fails here in mobile-webkit, recorded 2026-12-19).
  await button.tap();
  await expect(page.getByRole("status")).toHaveText("Playing");
  await page.getByRole("button", { name: "Stop" }).tap();
  await expect(page.getByRole("status")).toHaveText("Stopped");
  // The control: the last tap is reported as a hover, so that an unlit border shows the rule.
  expect(await button.evaluate((element) => element.matches(":hover"))).toBe(true);
  await expect(button).toHaveCSS("border-color", border);
});

test("says, accessibly, when the browser keeps the audio paused after Resume", async ({ page }) => {
  await trackAudio(page);
  await page.goto("./?muted");
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  await suspendAudio(page);
  await expect(page.getByRole("status")).toHaveText("Paused by the browser");
  // The browser refuses to resume: the context answers, and stays suspended.
  await page.evaluate(() => {
    Reflect.set(Object(Reflect.get(window, "audio")), "resume", () => Promise.resolve());
  });
  await page.getByRole("button", { name: "Resume" }).click();
  await expect(page.getByRole("alert")).toHaveText(REFUSED);
  await expect(page.getByRole("status")).toHaveText("Paused by the browser");
  expect(await page.evaluate((): unknown => Reflect.get(Object(Reflect.get(window, "audio")), "state"))).toBe("suspended");
  await expect(page.getByRole("button", { name: "Resume" })).toHaveAttribute("aria-describedby", "player-alert");
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
});

/**
 * The player awaits the engine's `ready` before it resumes the context: every engine of the
 * browser projects must construct the processor, and so settle `ready`, while the context is
 * still suspended, or the start never ends. The page suspends each context it creates at
 * once, whatever the engine's policy for a context created in a click, and records the
 * context's state when the engine node is constructed and when the player first resumes it.
 */
test("starts from a context still suspended: the engine gets ready before the player resumes it", async ({ page }) => {
  await page.addInitScript(() => {
    const seen: string[] = [];
    Reflect.set(window, "seen", seen);
    const Native = window.AudioContext;
    window.AudioContext = class extends Native {
      constructor(options?: AudioContextOptions) {
        super(options);
        void this.suspend();
        const resume = this.resume.bind(this);
        this.resume = () => {
          seen.push(`resume while ${this.state}`);
          return resume();
        };
      }
    };
    const NativeNode = window.AudioWorkletNode;
    window.AudioWorkletNode = class extends NativeNode {
      constructor(context: BaseAudioContext, name: string, options?: AudioWorkletNodeOptions) {
        super(context, name, options);
        seen.push(`${name} while ${context.state}`);
      }
    };
  });
  await page.goto("./?muted");
  // The control: nothing is recorded before Start, so what follows is the start's.
  expect(await page.evaluate((): unknown => Reflect.get(window, "seen"))).toStrictEqual([]);
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  expect(await page.evaluate((): unknown => Reflect.get(window, "seen"))).toStrictEqual(["poyetik-engine while suspended", "poyetik-tap while suspended", "resume while suspended"]);
});

test("says, accessibly, that it resumes while the browser has not answered Resume, and stops from there", async ({ page }) => {
  await trackAudio(page);
  await page.goto("./?muted");
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  await suspendAudio(page);
  await expect(page.getByRole("status")).toHaveText("Paused by the browser");
  // The browser never answers the resume: the context stays suspended, the page resuming.
  await page.evaluate(() => {
    Reflect.set(Object(Reflect.get(window, "audio")), "resume", () => new Promise(() => undefined));
  });
  await page.getByRole("button", { name: "Resume" }).click();
  await expect(page.getByRole("status")).toHaveText("Resuming…");
  const stop = page.getByRole("button", { name: "Stop" });
  await expect(stop).toHaveAttribute("aria-disabled", "false");
  expect(await page.evaluate((): unknown => Reflect.get(Object(Reflect.get(window, "audio")), "state"))).toBe("suspended");
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
  await stop.click();
  await expect(page.getByRole("status")).toHaveText("Stopped");
  // Firefox reads "closed" only once the close settles, after the page says it stopped.
  await expect.poll(() => page.evaluate((): unknown => Reflect.get(Object(Reflect.get(window, "audio")), "state"))).toBe("closed");
});

/** What the page's gain stage was told, and when: the calls on its gain, the clock's time with each. */
interface Scheduled {
  /** The call: a cancellation, a value set at a time, a linear ramp to it, or a value set at once (its time 0). */
  readonly call: string;
  /** The value set or ramped to, 0 for a cancellation. */
  readonly value: number;
  /** The time the call names, in seconds of the audio clock. */
  readonly time: number;
}

/** Whether `value` is one {@link Scheduled} call, as {@link recordTheGain} records it. */
function isScheduled(value: unknown): value is Scheduled {
  return typeof value === "object" && value !== null && typeof Reflect.get(value, "call") === "string" && typeof Reflect.get(value, "value") === "number" && typeof Reflect.get(value, "time") === "number";
}

/**
 * Records, in the page, every call scheduling the gain of a Web Audio node `GainNode` built with a gain of 0
 * (the player's gain stage, and its mute), in `window.scheduled`; the text of the status at
 * each change, with the button's `aria-disabled`, cursor and opacity at that moment, joined
 * by `|`, in `window.statuses`, and how many contexts the page had closed then, in
 * `window.closesAtStatus`, each at the index of its status; and the audio clock's time when
 * the page closes a context, in `window.closedAt`.
 */
async function recordTheGain(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const scheduled: { call: string; value: number; time: number }[] = [];
    const statuses: string[] = [];
    const closedAt: number[] = [];
    const closesAtStatus: number[] = [];
    Reflect.set(window, "closesAtStatus", closesAtStatus);
    Reflect.set(window, "scheduled", scheduled);
    Reflect.set(window, "statuses", statuses);
    Reflect.set(window, "closedAt", closedAt);
    // Held strongly: WebKit may collect the wrapper of a parameter nothing else holds and
    // hand out a new one, which a weak set would no longer know.
    const stages = new Set<AudioParam>();
    const NativeGain = window.GainNode;
    window.GainNode = class extends NativeGain {
      constructor(context: BaseAudioContext, options?: GainOptions) {
        super(context, options);
        if (options?.gain === 0) {
          stages.add(this.gain);
        }
      }
    };
    /** Replaces the method `name` of `target` by one that records `entry` of its arguments, then calls the browser's. */
    const recording = (target: object, name: string, entry: (self: unknown, args: readonly number[]) => void): void => {
      const native: unknown = Reflect.get(target, name);
      if (typeof native !== "function") {
        throw new Error(`no ${name} to record`);
      }
      Reflect.set(target, name, function (this: unknown, ...args: number[]): unknown {
        entry(this, args);
        const result: unknown = Reflect.apply(native, this, args);
        return result;
      });
    };
    for (const [name, call] of [
      ["cancelScheduledValues", "cancel"],
      ["setValueAtTime", "set"],
      ["linearRampToValueAtTime", "ramp"],
    ] as const) {
      recording(AudioParam.prototype, name, (receiver, args) => {
        if (receiver instanceof AudioParam && stages.has(receiver)) {
          const [first = Number.NaN, second = Number.NaN] = args;
          scheduled.push(call === "cancel" ? { call, value: 0, time: first } : { call, value: first, time: second });
        }
      });
    }
    // A value set at once, untimed: what the player does where the clock is no time.
    const value = Object.getOwnPropertyDescriptor(AudioParam.prototype, "value");
    const set: unknown = value === undefined ? undefined : Reflect.get(value, "set");
    if (value === undefined || typeof set !== "function") {
      throw new Error("no value of AudioParam to record");
    }
    Object.defineProperty(AudioParam.prototype, "value", {
      ...value,
      set(this: AudioParam, at: number) {
        if (stages.has(this)) {
          scheduled.push({ call: "value", value: at, time: 0 });
        }
        Reflect.apply(set, this, [at]);
      },
    });
    recording(AudioContext.prototype, "close", (receiver) => {
      if (receiver instanceof AudioContext) {
        // A test's read of the clock, compared, never scheduled on: no time reads as NaN, and fails.
        closedAt.push(Reflect.get(receiver, "currentTime"));
      }
    });
    new MutationObserver(() => {
      const status = document.querySelector("[role=status]");
      const button = document.querySelector("button");
      if (status !== null && button !== null) {
        const style = getComputedStyle(button);
        statuses.push([status.textContent, button.getAttribute("aria-disabled"), style.cursor, style.opacity].join("|"));
        closesAtStatus.push(closedAt.length);
      }
    }).observe(document, { subtree: true, childList: true, characterData: true });
  });
}

/**
 * The list {@link recordTheGain} (or, under `said` and `noticed`, {@link recordTheLiveRegion})
 * recorded in the page under `name`.
 */
async function recorded(page: Page, name: "scheduled" | "statuses" | "closesAtStatus" | "closedAt" | "said" | "noticed"): Promise<readonly unknown[]> {
  const value = await page.evaluate((key): unknown => Reflect.get(window, key), name);
  if (!Array.isArray(value)) {
    throw new Error(`no ${name} recorded: the init script did not run`);
  }
  // `Array.isArray` narrows to `any[]`: the typed assignment drops the `any`, which no cast may.
  const list: readonly unknown[] = value;
  return list;
}

/** The gain calls {@link recordTheGain} recorded, each checked. */
async function scheduledCalls(page: Page): Promise<readonly Scheduled[]> {
  return (await recorded(page, "scheduled")).filter(isScheduled);
}

/** The audio clock's times at each close {@link recordTheGain} recorded. */
async function closes(page: Page): Promise<readonly number[]> {
  return (await recorded(page, "closedAt")).filter((each) => typeof each === "number");
}

/** The page's audio clock now, in seconds. */
async function clockNow(page: Page): Promise<number> {
  return page.evaluate(() => Number(Reflect.get(Object(Reflect.get(window, "audio")), "currentTime")));
}

/**
 * Whether each engine, on each platform, closes a context whose audio clock has not moved
 * yet when asked to: Playwright's WebKit on macOS may leave it running, its close pending
 * (`spec/limitations.md`, "A context closed before its clock moved, in WebKit", seen
 * 2026-12-08 in runs of the cancel below), so a cancel there is proven by the close it asks
 * for, not by the context's state. Every pair has its row, so that a platform added has
 * one: on Linux, where CI runs, WebKit had not been observed before this row, and the
 * cancel holds it to closing.
 */
const CLOSES_UNRENDERED: Readonly<Record<`${Engine} on ${Platform}`, boolean>> = {
  "chromium on darwin": true,
  "chromium on linux": true,
  "firefox on darwin": true,
  "firefox on linux": true,
  "webkit on darwin": false,
  "webkit on linux": true,
};

/** Whether `browserName` closes an unrendered context on the platform running the tests ({@link CLOSES_UNRENDERED}); fails on a platform with no row, asking to record it. */
function closesUnrendered(browserName: Engine): boolean {
  const row = Object.entries(CLOSES_UNRENDERED).find(([pair]) => pair === `${browserName} on ${process.platform}`);
  if (row === undefined) {
    throw new Error(`no row for ${browserName} on ${process.platform} in CLOSES_UNRENDERED: record whether it closes a context whose clock has not moved`);
  }
  return row[1];
}

test("cancels a start: it closes its context at once, and never plays it", async ({ page, browserName }) => {
  await trackAudio(page);
  await recordTheGain(page);
  // The engine is held until the start is cancelled.
  let release = (): void => undefined;
  const loaded = new Promise<undefined>((resolve) => {
    release = () => {
      resolve(undefined);
    };
  });
  await page.route("**/engine-128*.wasm", async (route) => {
    await loaded;
    await route.continue();
  });
  await page.goto("./?muted");
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Starting…");
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByRole("status")).toHaveText("Stopped");
  await expect.poll(() => closes(page)).toHaveLength(1);
  if (closesUnrendered(browserName)) {
    await expect.poll(() => page.evaluate((): unknown => Reflect.get(Object(Reflect.get(window, "audio")), "state"))).toBe("closed");
  }
  release();
  // Started again, the page plays in a second context: the first one never faded in.
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  expect(await page.evaluate((): unknown => Reflect.get(window, "contexts"))).toBe(2);
  expect((await scheduledCalls(page)).filter((each) => each.call === "ramp")).toHaveLength(1);
});

test("fades in and out on the audio clock, saying it stops while the fade out runs, then closes the context", async ({ page }) => {
  await trackAudio(page);
  await recordTheGain(page);
  await page.goto("./?muted");
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  // The fade in: from silence to the page's gain (0.25) over its fade (0.02 s).
  const [cancelIn, setIn, rampIn] = await scheduledCalls(page);
  expect([cancelIn?.call, setIn?.call, setIn?.value, rampIn?.call, rampIn?.value]).toStrictEqual(["cancel", "set", 0, "ramp", 0.25]);
  expect([cancelIn?.time, rampIn?.time]).toStrictEqual([setIn?.time, (setIn?.time ?? 0) + 0.02]);
  // Stopped once the fade in has ended: the fade out starts from the full gain.
  await expect.poll(() => clockNow(page)).toBeGreaterThan(rampIn?.time ?? Infinity);
  await page.getByRole("button", { name: "Stop" }).click();
  await expect(page.getByRole("status")).toHaveText("Stopped");
  const [, , , cancelOut, setOut, rampOut] = await scheduledCalls(page);
  expect([cancelOut?.call, setOut?.call, setOut?.value, rampOut?.call, rampOut?.value]).toStrictEqual(["cancel", "set", 0.25, "ramp", 0]);
  expect([cancelOut?.time, rampOut?.time]).toStrictEqual([setOut?.time, (setOut?.time ?? 0) + 0.02]);
  // The context closes only once its clock has reached the end of the fade out.
  await expect.poll(() => closes(page)).toHaveLength(1);
  const [closed] = await closes(page);
  expect(closed).toBeGreaterThanOrEqual(rampOut?.time ?? Infinity);
  // Stopping was said while the fade ran, the button inert then (a wait cursor, dimmed), as
  // the stylesheet declares, and active again once stopped.
  const statuses = await recorded(page, "statuses");
  expect(statuses.find((each) => typeof each === "string" && each.startsWith("Stopping…|"))).toBe("Stopping…|true|wait|0.6");
  expect(statuses.at(-1)).toBe("Stopped|false|pointer|1");
  // The button's copies of every label size it, unseen.
  const sizers = page.locator("button > .sizer");
  expect(await sizers.allTextContents()).toStrictEqual([...BUTTON_LABELS]);
  expect(await sizers.evaluateAll((spans) => spans.map((span) => getComputedStyle(span).visibility))).toStrictEqual(BUTTON_LABELS.map(() => "hidden"));
});

/**
 * Makes every audio context of the page report its clock as no time (NaN) while
 * `window.noClock` is true, as a browser may while its context runs; the clock reads as the
 * browser's again once it is false. Off at first.
 */
async function emulateNoClock(page: Page): Promise<void> {
  await page.addInitScript(() => {
    Reflect.set(window, "noClock", false);
    const clock = Object.getOwnPropertyDescriptor(BaseAudioContext.prototype, "currentTime");
    const read: unknown = clock === undefined ? undefined : Reflect.get(clock, "get");
    if (clock === undefined || typeof read !== "function") {
      throw new Error("no audio clock to emulate");
    }
    Object.defineProperty(BaseAudioContext.prototype, "currentTime", {
      ...clock,
      get(this: BaseAudioContext): number {
        const now: unknown = Reflect.apply(read, this, []);
        return Reflect.get(window, "noClock") === true ? Number.NaN : Number(now);
      },
    });
  });
}

/** Sets whether the page's audio clock reads as no time ({@link emulateNoClock}), and proves it took effect. */
async function noClock(page: Page, on: boolean): Promise<void> {
  await page.evaluate((value) => Reflect.set(window, "noClock", value), on);
  const reads = await page.evaluate(() => {
    const audio: unknown = Reflect.get(window, "audio");
    return audio instanceof AudioContext ? Number.isNaN(Reflect.get(audio, "currentTime")) : "no context";
  });
  expect(reads).toBe(on);
}

test("starts on a running context whose clock is no time silent, says Starting until it is a time, then fades in", async ({ page }) => {
  await trackAudio(page);
  await recordTheGain(page);
  await emulateNoClock(page);
  await page.goto("./?muted");
  // No time from the first read of the start.
  await page.evaluate(() => Reflect.set(window, "noClock", true));
  await page.getByRole("button", { name: "Start" }).click();
  // Silenced at once, untimed: no ramp, and still starting, never playing silent.
  await expect.poll(async () => (await scheduledCalls(page)).map(({ call, value }) => `${call} ${String(value)}`)).toStrictEqual(["cancel 0", "value 0"]);
  await noClock(page, true);
  await expect(page.getByRole("status")).toHaveText("Starting…");
  await noClock(page, false);
  await expect(page.getByRole("status")).toHaveText("Playing");
  const [, , , setIn, rampIn] = await scheduledCalls(page);
  expect([setIn?.call, setIn?.value, rampIn?.call, rampIn?.value, rampIn?.time]).toStrictEqual(["set", 0, "ramp", 0.25, (setIn?.time ?? 0) + 0.02]);
});

test("says it resumes, silent, while a resumed context's clock is no time, then plays once it fades in", async ({ page }) => {
  await trackAudio(page);
  await recordTheGain(page);
  await emulateNoClock(page);
  await page.goto("./?muted");
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  // The clock is no time from before the suspension: the fade in the suspension arms is
  // silence at once, untimed, due until the clock is a time again.
  await noClock(page, true);
  await suspendAudio(page);
  await expect(page.getByRole("status")).toHaveText("Paused by the browser");
  expect((await scheduledCalls(page)).slice(-2).map(({ call, value }) => `${call} ${String(value)}`)).toStrictEqual(["cancel 0", "value 0"]);
  await page.getByRole("button", { name: "Resume" }).click();
  // Running again, its clock still no time: resuming, silent, never playing.
  await expect(page.getByRole("status")).toHaveText("Resuming…");
  expect((await scheduledCalls(page)).slice(-2).map(({ call, value }) => `${call} ${String(value)}`)).toStrictEqual(["cancel 0", "value 0"]);
  await noClock(page, false);
  await expect(page.getByRole("status")).toHaveText("Playing");
  const [ramp] = (await scheduledCalls(page)).slice(-1);
  expect([ramp?.call, ramp?.value]).toStrictEqual(["ramp", 0.25]);
});

test("stops a playing context whose clock turned to no time at once, silent, untimed, never failing", async ({ page }) => {
  await trackAudio(page);
  await recordTheGain(page);
  await emulateNoClock(page);
  await page.goto("./?muted");
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  const before = (await scheduledCalls(page)).length;
  await noClock(page, true);
  await page.getByRole("button", { name: "Stop" }).click();
  await expect(page.getByRole("status")).toHaveText("Stopped");
  expect((await scheduledCalls(page)).slice(before).map(({ call, value }) => `${call} ${String(value)}`)).toStrictEqual(["cancel 0", "value 0"]);
  await expect.poll(() => closes(page)).toHaveLength(1);
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("fails while playing by fading out, then closing the context, saying so at once", async ({ page }) => {
  await trackAudio(page);
  await recordTheGain(page);
  await page.addInitScript(() => {
    const NativeNode = window.AudioWorkletNode;
    window.AudioWorkletNode = class extends NativeNode {
      constructor(context: BaseAudioContext, name: string, options?: AudioWorkletNodeOptions) {
        super(context, name, options);
        if (name === "poyetik-engine") {
          Reflect.set(window, "engine", this);
        }
      }
    };
  });
  await page.goto("./?muted");
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  const [, , rampIn] = await scheduledCalls(page);
  await expect.poll(() => clockNow(page)).toBeGreaterThan(rampIn?.time ?? Infinity);
  // The engine fails on the audio thread: its processor refuses a command it cannot read,
  // which the playground, that sets nothing live, takes for a failure of its engine.
  await page.evaluate(() => {
    const engine: unknown = Reflect.get(window, "engine");
    if (!(engine instanceof AudioWorkletNode)) {
      throw new Error("no engine node: the init script did not run");
    }
    engine.port.postMessage("not a command");
  });
  await expect(page.getByRole("status")).toHaveText("Failed");
  await expect(page.getByRole("alert")).toHaveText(explain("engine"));
  // Said at once: "Failed" was first shown before any context closed.
  const statuses = await recorded(page, "statuses");
  const failedAt = statuses.findIndex((each) => typeof each === "string" && each.startsWith("Failed|"));
  expect([failedAt >= 0, (await recorded(page, "closesAtStatus"))[failedAt]]).toStrictEqual([true, 0]);
  const [, , , cancelOut, setOut, rampOut] = await scheduledCalls(page);
  expect([cancelOut?.call, setOut?.call, setOut?.value, rampOut?.call, rampOut?.value]).toStrictEqual(["cancel", "set", 0.25, "ramp", 0]);
  await expect.poll(() => closes(page)).toHaveLength(1);
  const [closed] = await closes(page);
  expect(closed).toBeGreaterThanOrEqual(rampOut?.time ?? Infinity);
});

/**
 * The layouts the button and the status are checked in: the narrowest width the page
 * supports, also in a font wider than any platform's default (the generic monospace,
 * about 0.6 em per character), since the fonts a platform falls back to decide whether
 * a status fits beside the button; and the default width.
 */
const LAYOUTS: readonly { readonly width?: number; readonly font?: string }[] = [{ width: 320 }, { width: 320, font: "monospace" }, {}];

for (const { width, font } of LAYOUTS) {
  test(`keeps the button a 44 px target, as wide whatever it says, and the status in place, at ${width === undefined ? "the default width" : `${String(width)} px`}${font === undefined ? "" : ` in ${font}`}`, async ({ page }) => {
    if (width !== undefined) {
      await page.setViewportSize({ width, height: 640 });
    }
    await trackAudio(page);
    // The engine is held until released: the start stays in progress (the button cancels it).
    let release = (): void => undefined;
    const loaded = new Promise<undefined>((resolve) => {
      release = () => {
        resolve(undefined);
      };
    });
    await page.route("**/*.wasm", async (route) => {
      await loaded;
      await route.continue();
    });
    await page.goto("./?muted");
    const button = page.getByRole("button");
    const status = page.getByRole("status");
    if (font !== undefined) {
      // Through the CSSOM, which the page's CSP allows. At the default size, 16 px, written
      // out: browsers shrink the default size of the generic monospace alone (to 13 px).
      // The emulation took effect.
      await page.evaluate((family) => {
        document.documentElement.style.font = `16px ${family}`;
      }, font);
      expect(await status.evaluate((element) => [getComputedStyle(element).fontFamily, getComputedStyle(element).fontSize])).toStrictEqual([font, "16px"]);
    }
    /** Where the button and the status are, and how large the button is. */
    const geometry = async (): Promise<{ width: number; height: number; status: number }> => {
      const box = await button.boundingBox();
      const text = await status.boundingBox();
      return { width: box?.width ?? 0, height: box?.height ?? 0, status: text?.x ?? 0 };
    };
    const seen = new Map<string, { width: number; height: number; status: number }>();
    seen.set("Start", await geometry());
    await button.click();
    await expect(button).toHaveAccessibleName("Cancel");
    seen.set("Cancel", await geometry());
    release();
    await expect(status).toHaveText("Playing");
    seen.set("Stop", await geometry());
    await suspendAudio(page);
    await expect(button).toHaveAccessibleName("Resume");
    seen.set("Resume", await geometry());
    expect([...seen.keys()].sort()).toStrictEqual([...BUTTON_LABELS].sort());
    const [first] = seen.values();
    for (const [label, measured] of seen) {
      expect(measured.height, label).toBeGreaterThanOrEqual(44);
      expect(measured, label).toStrictEqual(first);
    }
    if (font !== undefined) {
      // The control: on one line, the longest status is wider than the room beside the
      // button, so the layout above was put to the test.
      const [needed, room] = await status.evaluate((element) => {
        const context = document.createElement("canvas").getContext("2d");
        const controls = element.parentElement;
        const before = element.previousElementSibling;
        if (context === null || controls === null || before === null) {
          return [0, 0];
        }
        context.font = getComputedStyle(element).font;
        const gap = Number.parseFloat(getComputedStyle(controls).columnGap);
        return [context.measureText(element.textContent).width, controls.getBoundingClientRect().right - before.getBoundingClientRect().right - gap];
      });
      expect(await status.textContent()).toBe("Paused by the browser");
      expect(room).toBeGreaterThan(0);
      expect(needed).toBeGreaterThan(room);
    }
  });
}

test("explains a failure next to the button, accessibly, and can start again", async ({ page }) => {
  // The engine's request refused, and the square's too, which the page logs as an error.
  expected = new RegExp(`\\.wasm|status of 404|^console error: ${LOGGED}`, "u");
  await page.route("**/*.wasm", (route) => route.fulfill({ status: 404, body: "" }));
  await page.goto("./?muted");
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Failed");
  await expect(page.getByRole("alert")).toHaveText(explain("load"));
  await expect(page.getByRole("button", { name: "Start" })).toHaveAttribute("aria-describedby", "player-alert");
  // The detail, for those who debug, is shown on demand and names what could not be loaded
  // (the square's own failure, its module refused too, has its own details).
  const details = page.getByRole("group").filter({ has: page.getByText(/cannot load the engine/u) });
  await expect(details.locator("code")).toBeHidden();
  await details.getByText(SOUND_DETAILS).click();
  // The square's module refused too: two disclosures, each named by what failed.
  expect(await page.locator("summary").allTextContents()).toStrictEqual([SOUND_DETAILS, SQUARE_DETAILS]);
  await expect(details.locator("code")).toHaveText(/^Error: cannot load the engine from \S+\.wasm \(HTTP 404\)$/);
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);

  await page.unroute("**/*.wasm");
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("says the square cannot be shown, accessibly, when the page module cannot load", async ({ page }) => {
  // The build names the module page-<hash>.wasm. The page logs the square's failure as an error.
  expected = new RegExp(`page[^/]*\\.wasm|status of 404|^console error: ${LOGGED}`, "u");
  await page.route(/\/page[^/]*\.wasm$/u, (route) => route.fulfill({ status: 404, body: "" }));
  await page.goto("./?muted");
  const line = `${FAILED} ${REMEDY[CAUSE.download]}`;
  const announced = page.getByTestId("square-failure");
  await expect(announced).toHaveText(line);
  await expect(announced).toHaveAttribute("aria-live", "polite");
  // Said once, by the live region, and still describing the canvas.
  await expect(page.getByText(line)).toHaveCount(1);
  await expect(page.getByRole("img", { name: NAMES.failed })).toHaveAccessibleDescription(line);
  // The box's own black, never an empty gray box.
  await expect(page.getByRole("img", { name: NAMES.failed })).toHaveCSS("background-color", "rgb(0, 0, 0)");
  const details = page.getByRole("region", { name: "Square" }).getByRole("group");
  await details.getByText(SQUARE_DETAILS).click();
  await expect(details.locator("code")).toHaveText(/page[^/]*\.wasm \(HTTP 404\)$/u);
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
  // Logged once, as the error it is: the load's own, with its cause.
  await expect.poll(() => errors.filter((error) => error.startsWith(`console error: ${LOGGED}`))).toStrictEqual([`console error: ${LOGGED}${String(await details.locator("code").textContent())}`]);
});

test("shows the square's black before its first image, accessibly, and when it cannot be shown", async ({ page }) => {
  // The page module is held until released: the square stays loading.
  let release = (): void => undefined;
  const loaded = new Promise<undefined>((resolve) => {
    release = () => {
      resolve(undefined);
    };
  });
  await page.route(/\/page[^/]*\.wasm$/u, async (route) => {
    await loaded;
    await route.continue();
  });
  await page.goto("./?muted");
  const loading = page.getByRole("img", { name: NAMES.loading, exact: true });
  await expect(loading).toHaveCSS("background-color", "rgb(0, 0, 0)");
  // The loading state audited in a real browser, as every state of the square the keyboard law
  // reaches is, every disclosure open; its switch to the CPU, and its states after a lost GPU,
  // in jsdom alone, with no contrast.
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
  await expect(loading).toBeVisible();
  release();
  await expect(page.getByRole("img", { name: NAMES.still, exact: true })).toHaveCSS("background-color", "rgb(0, 0, 0)");
  // Control: the oscilloscope's canvas keeps the page's surface, not the square's black.
  await expect(page.getByRole("img", { name: "Waveform of the engine output" })).not.toHaveCSS("background-color", "rgb(0, 0, 0)");
});

test("is accessible once stopped again", async ({ page }) => {
  await page.goto("./?muted");
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  await page.getByRole("button", { name: "Stop" }).click();
  await expect(page.getByRole("status")).toHaveText("Stopped");
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
});

test("declares its Content Security Policy and breaks none of it while playing", async ({ page }) => {
  // The control below makes the browser report a blocked image (and a request refused).
  expected = /blocked\.png/;
  await page.addInitScript(() => {
    const seen: string[] = [];
    Reflect.set(window, "violations", seen);
    document.addEventListener("securitypolicyviolation", (event) => {
      seen.push(`${event.violatedDirective} ${event.blockedURI}`);
    });
  });
  await page.goto("./?muted");
  await expect(page.locator('meta[http-equiv="Content-Security-Policy"]')).toHaveAttribute("content", CSP);
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByTestId("frequency")).toHaveText(SINE_HERTZ);
  await page.getByRole("button", { name: "Stop" }).click();
  await expect(page.getByRole("status")).toHaveText("Stopped");
  const violations = (): Promise<unknown> => page.evaluate((): unknown => Reflect.get(window, "violations"));
  expect(await violations()).toStrictEqual([]);
  // Control: the policy is enforced and violations are seen. An image from another site
  // is blocked before any request.
  await page.evaluate(() => {
    const image = document.createElement("img");
    image.src = "https://example.invalid/blocked.png";
    document.body.append(image);
  });
  await expect.poll(violations).toStrictEqual(["img-src https://example.invalid/blocked.png"]);
});

test("refuses a string given to a sink of HTML, under Trusted Types, and lets text through", async ({ page }) => {
  // The browser reports the refusal on its console, which the probe causes, each in its own
  // words: Firefox 159 names the injection sink and the directive, and every error Chromium 158
  // and WebKit 27.2 logged names `TrustedHTML` (seen 2026-12-08, the projects of this suite).
  expected = /TrustedHTML|injection sink because it violates the following directive: “require-trusted-types-for ’script’“/u;
  await page.addInitScript(() => {
    const seen: string[] = [];
    Reflect.set(window, "violations", seen);
    document.addEventListener("securitypolicyviolation", (event) => {
      seen.push(`${event.violatedDirective} ${event.sample}`);
    });
  });
  await page.goto("./?muted");
  await expect(page.locator('meta[http-equiv="Content-Security-Policy"]')).toHaveAttribute("content", CSP);
  const tried = await page.evaluate(() => {
    const element = document.createElement("div");
    // Control: text set as text, which no policy governs, goes through.
    element.textContent = "<b>text</b>";
    let markup = "assigned";
    try {
      // The sink the shared lint refuses as `.innerHTML =`; reached through `Reflect.set`,
      // beyond its syntax rule, on purpose: what this probe asks is whether the browser refuses it.
      Reflect.set(element, "innerHTML", "<b>markup</b>");
    } catch (error) {
      markup = error instanceof TypeError ? "TypeError" : String(error);
    }
    return { text: element.textContent, markup, children: element.childElementCount };
  });
  expect(tried).toStrictEqual({ text: "<b>text</b>", markup: "TypeError", children: 0 });
  await expect.poll((): Promise<unknown> => page.evaluate((): unknown => Reflect.get(window, "violations"))).toStrictEqual(["require-trusted-types-for Element innerHTML|<b>markup</b>"]);
});

test("gives the oscilloscope one backing pixel per device pixel", async ({ page }) => {
  await page.goto("./?muted");
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByTestId("frequency")).toHaveText(SINE_HERTZ);
  const canvas = page.getByRole("img", { name: "Waveform of the engine output" });
  const size = (): Promise<{ width: number; expected: number }> =>
    canvas.evaluate((element) => {
      if (!(element instanceof HTMLCanvasElement)) {
        throw new Error("not a canvas");
      }
      return { width: element.width, expected: Math.round(element.clientWidth * window.devicePixelRatio) };
    });
  await expect.poll(async () => {
    const { width, expected: wanted } = await size();
    return width === wanted;
  }).toBe(true);
  await expect(canvas).toHaveAttribute("aria-describedby", "scope-readout scope-note");
});

/** A browser engine Playwright runs: the key of every per-engine table, so that an engine added has its row. */
type Engine = PlaywrightWorkerOptions["browserName"];

/**
 * The engines that apply forced colors when Playwright emulates them. WebKit matches the
 * media query but forces no color (it has no forced colors mode): there the test proves
 * nothing about the canvas, a known limit it states rather than passing silently.
 */
const FORCED_COLORS: Readonly<Record<Engine, boolean>> = { chromium: true, firefox: true, webkit: false };

test("keeps the colors of the oscilloscope and the square in forced colors (high contrast)", async ({ page, browserName }) => {
  // The page text follows the system colors there; each canvas keeps its own background
  // and border, against which its picture was designed (forced-color-adjust: none).
  await page.goto("./?muted");
  for (const canvas of [page.getByRole("img", { name: "Waveform of the engine output" }), page.locator("canvas.square")]) {
    await page.emulateMedia({ forcedColors: "none" });
    /** The background and border of the canvas, and the color of the page text: the control, which forced colors change. */
    const colors = (): Promise<{ canvas: string; text: string; forced: boolean }> =>
      canvas.evaluate((element) => ({
        canvas: `${getComputedStyle(element).backgroundColor} ${getComputedStyle(element).borderColor}`,
        text: getComputedStyle(document.body).color,
        forced: matchMedia("(forced-colors: active)").matches,
      }));
    const normal = await colors();
    expect(normal.forced).toBe(false);
    await page.emulateMedia({ forcedColors: "active", colorScheme: "light" });
    const forced = await colors();
    expect(forced.forced).toBe(true);
    // Control: the page text changed, so forced colors were applied (except where the engine
    // has no such mode), and the canvas kept its colors.
    expect(forced.text !== normal.text).toBe(FORCED_COLORS[browserName]);
    expect(forced.canvas).toBe(normal.canvas);
  }
});

for (const rate of SAMPLE_RATES) {
  test(`plays the ${String(SINE_FREQUENCY)} Hz sine on a device at ${String(rate)} Hz`, async ({ page }) => {
    await trackAudio(page, rate);
    await page.goto("./?muted");
    await page.getByRole("button", { name: "Start" }).click();
    await expect(page.getByTestId("rate")).toHaveText(`${String(rate)} Hz`);
    await expectLimitedPeak(page);
    // Measured only up to a twentieth of the rate: not at 8 kHz, where the sine is above 400 Hz.
    await expect(page.getByTestId("frequency")).toHaveText(SINE_FREQUENCY <= rate * MAX_FREQUENCY_RATIO ? SINE_HERTZ : "—");
  });
}

test("runs in a time zone and a locale of the test matrix, not the machine's", async ({ page }, testInfo) => {
  const { timezoneId, locale } = testInfo.project.use;
  expect(TIME_ZONES).toContain(timezoneId);
  expect(LOCALES).toContain(locale);
  // Neither the time zone nor the locale a browser has unemulated: the emulation can be seen.
  // The control is this machine's own zone, which an unemulated browser takes, not one runner's.
  const host = unemulated();
  expect([timezoneId === host.timezoneId, locale === host.locale]).toStrictEqual([false, false]);
  await page.goto("./?muted");
  // The emulation took effect in the page itself.
  expect(await page.evaluate(() => Intl.DateTimeFormat().resolvedOptions().timeZone)).toBe(timezoneId);
  // Compared in their maximal form: WebKit drops a region its language implies ("ja-JP" reads "ja").
  const maximal = (tag: string): string => new Intl.Locale(tag).maximize().toString();
  const [language, formatting] = await page.evaluate(() => [navigator.language, Intl.DateTimeFormat().resolvedOptions().locale]);
  const wanted = maximal(locale ?? "");
  expect([maximal(language), maximal(formatting)]).toStrictEqual([wanted, wanted]);
});

/** The page module, as its package builds it, with the square of the playground set up: the reference the canvas is compared with. */
async function squareReference(): Promise<PageModule> {
  return PageModule.instantiate(readFileSync(new URL(import.meta.resolve("@poyetik/web-page/page.wasm"))), SQUARE);
}

/**
 * What the square's canvas shows and the audio clock says now, the canvas found by its exact
 * `name` (the name of the phase the test expects); needs {@link trackAudio}.
 */
async function squareNow(page: Page, name: string): Promise<SquareNow> {
  return page.getByRole("img", { name, exact: true }).evaluate(readSquare);
}

/**
 * The image of the square the canvas shows, searched among the `span` images up to
 * `latest` (the images repeat every sweep, two seconds: a span shorter than a sweep finds
 * one at most); undefined when none matches.
 */
function shownImage(reference: PageModule, pixels: string, latest: bigint, span: number): bigint | undefined {
  const shown = Buffer.from(pixels, "base64");
  for (let index = latest; index > latest - BigInt(span) && index >= 0n; index -= 1n) {
    const bytes = reference.display(index);
    if (shown.equals(new Uint8Array(bytes.buffer, bytes.byteOffset, bytes.length))) {
      return index;
    }
  }
  return undefined;
}

/**
 * The images {@link shownImage} searches, back from the clock's: one second of images
 * ({@link SQUARE}'s rate, rounded up), half a sweep, far more than a repaint lags.
 */
const SECOND_OF_IMAGES = Math.ceil(SQUARE.rate[0] / SQUARE.rate[1]);

/**
 * The one engine and platform whose audio clock holds still for a while each time a stream
 * starts: WebKit on Linux, through PulseAudio. Measured on 2026-11-25 with a bare page and no
 * code of the playground's (an AudioContext alone, then with an oscillator, then with a no-op
 * worklet), in Playwright's Linux image with CI's null sink: once per new context and once
 * per resume, about 0.3 s after it, it holds 140 to 946 ms, then catches up in one jump, and
 * never again in a 60 s run; never without PulseAudio, never in Firefox on the same sink. A
 * test reading the clock in the first second (as {@link clockSamples} does first) samples
 * inside that hold. Every other engine and platform keeps the strict law of
 * {@link followsTheClock}: its 20 repaints in a row, never more.
 */
const STALLS_AT_START: Readonly<{ engine: Engine; platform: Platform }> = { engine: "webkit", platform: "linux" };

/**
 * How long, by the page's own repaint stamps, {@link followsTheClock} keeps sampling on
 * {@link STALLS_AT_START} for the clock to move: over three times the longest hold measured
 * (946 ms), so that only a clock that truly stops fails.
 */
const STALL_BOUND_MS = 3000;

/**
 * Holds that the square follows the audio clock at every repaint, `samples` repaints in a
 * row, each a new one (its animation frame's timestamp later than the last read's), once it
 * first does: the image the canvas shows is exactly the image of the clock its last repaint
 * read, which lies between the clock read before the repaint's first callback and after its
 * last (`recordRepaints`), the frame of each as the page computes it (`frameAt`), however
 * slowly the machine repaints and however the browser coarsens its clock; and the images
 * shown change, so that a canvas stuck on one image cannot pass. On {@link STALLS_AT_START}
 * only, it keeps sampling past `samples`, each repaint held to the clock the same way, until
 * the clock has moved two images or {@link STALL_BOUND_MS} of repaints went by. Needs
 * {@link trackAudio} before the page loads.
 */
async function followsTheClock(page: Page, reference: PageModule, samples = 20): Promise<void> {
  /** The image shown now, the images of the clock around the last repaint, and its stamp; null before a repaint saw a running clock. */
  const read = async (): Promise<{ shown: bigint | undefined; earliest: bigint; latest: bigint; stamp: number } | null> => {
    const { pixels, repaint } = await squareNow(page, NAMES.sweeping);
    if (repaint === null) {
      return null;
    }
    const image = (time: number): bigint => reference.imageAt(frameAt(time, repaint.rate), repaint.rate, SQUARE.rate);
    const [earliest, latest] = [image(repaint.before), image(repaint.after)];
    return { shown: shownImage(reference, pixels, latest, SECOND_OF_IMAGES), earliest, latest, stamp: repaint.stamp };
  };
  /** Whether `now` shows an image of its repaint's clock. */
  const follows = (now: Awaited<ReturnType<typeof read>>): boolean => now?.shown !== undefined && now.shown >= now.earliest && now.shown <= now.latest;
  // The first repaints after the start: once one has drawn the clock's image.
  await expect.poll(async () => follows(await read()), "the square drawing the clock's image").toBe(true);
  const shown = new Set<bigint | undefined>();
  const repaints: Awaited<ReturnType<typeof read>>[] = [];
  let last = -Infinity;
  const stalls = page.context().browser()?.browserType().name() === STALLS_AT_START.engine && process.platform === STALLS_AT_START.platform;
  /** On {@link STALLS_AT_START} only: whether the clock has not yet moved two images since the first sample, within {@link STALL_BOUND_MS} of repaints. */
  const held = (): boolean => {
    const [opening, newest] = [repaints.at(0), repaints.at(-1)];
    return stalls && opening !== undefined && opening !== null && newest !== undefined && newest !== null && newest.latest - opening.earliest < 2n && newest.stamp - opening.stamp < STALL_BOUND_MS;
  };
  // Every repaint sampled is held to the clock, a held clock's included.
  for (let sample = 0; sample < samples || held(); sample += 1) {
    // The next repaint, never a sleep: polled until a later animation frame was recorded.
    const polled: { read: Awaited<ReturnType<typeof read>> } = { read: null };
    await expect
      .poll(async () => {
        polled.read = await read();
        return polled.read?.stamp ?? last;
      }, "a new repaint")
      .toBeGreaterThan(last);
    const now = polled.read;
    expect(follows(now), `image ${String(now?.shown)} shown, the repaint's clock at images ${String(now?.earliest)} to ${String(now?.latest)}`).toBe(true);
    shown.add(now?.shown);
    repaints.push(now);
    last = now?.stamp ?? last;
  }
  // What a stalled clock or close repaints would show, if it fails: the clock's images at
  // the first and the last repaint, and the span of their stamps.
  const [first, end] = [repaints.at(0), repaints.at(-1)];
  expect(shown.size, `the square swept: the clock at images ${String(first?.earliest)} to ${String(end?.latest)}, the repaints ${String(first?.stamp)} to ${String(end?.stamp)}`).toBeGreaterThan(1);
}

/** A platform the end-to-end tests run on: the maintainer's Mac, and CI's Linux. */
type Platform = "darwin" | "linux";

/**
 * What WebGPU gives each engine on each platform, as measured: an adapter (the square drawn
 * on the GPU), no adapter, or no WebGPU at all (both drawn on the CPU). Chromium always has
 * one (SwiftShader on Linux, `CHROMIUM_GPU` in `playwright.config.ts`); Firefox headless has WebGPU but no
 * adapter on the Mac; WebKit has the Mac's GPU. Firefox's and WebKit's rows on Linux are
 * what their builds there ship (no WebGPU), to be confirmed by the first Linux run, which
 * {@link gpuOf} fails with what it saw otherwise.
 */
const GPU_OF: Readonly<Record<`${Engine} on ${Platform}`, "an adapter" | "no adapter" | "no WebGPU">> = {
  "chromium on darwin": "an adapter",
  "chromium on linux": "an adapter",
  "firefox on darwin": "no adapter",
  "firefox on linux": "no WebGPU",
  "webkit on darwin": "an adapter",
  "webkit on linux": "no WebGPU",
};

/** What WebGPU gives `browserName` on the platform running the tests ({@link GPU_OF}); fails on a platform with no row, asking to record it. */
function gpuOf(browserName: Engine): (typeof GPU_OF)[keyof typeof GPU_OF] {
  const row = Object.entries(GPU_OF).find(([pair]) => pair === `${browserName} on ${process.platform}`);
  if (row === undefined) {
    throw new Error(`no row for ${browserName} on ${process.platform} in GPU_OF: record what WebGPU gives it there`);
  }
  return row[1];
}

test("shows the first image of the square until the sound starts, then the image of the audio clock", async ({ page, browserName }) => {
  await trackAudio(page);
  await page.goto("./?muted");
  await expect(page.getByText(SWEEPING)).toBeVisible();
  // What draws it, exactly, as recorded for this engine on this platform.
  await expect(page.getByTestId("drawn-by")).toHaveText(gpuOf(browserName) === "an adapter" ? DRAWN_BY.gpu : DRAWN_BY.cpu);
  // Shown undistorted: the canvas's box has its images' proportions (to a pixel's rounding).
  const box = await page.getByRole("img", { name: NAMES.still, exact: true }).boundingBox();
  expect(Math.abs((box?.width ?? 0) / (box?.height ?? 1) - SQUARE.width / SQUARE.height), "16:9 on screen").toBeLessThan(0.02);
  const reference = await squareReference();
  // Polled, as after Stop: the first image is drawn in a task after the canvas is named.
  await expect.poll(async () => shownImage(reference, (await squareNow(page, NAMES.still)).pixels, 0n, 1), "the first image").toBe(0n);
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  // The image of the clock at the last repaint, exactly: never behind by a guessed bound.
  await followsTheClock(page, reference);
  await page.getByRole("button", { name: "Stop" }).click();
  await expect(page.getByRole("status")).toHaveText("Stopped");
  await expect.poll(async () => shownImage(reference, (await squareNow(page, NAMES.still)).pixels, 0n, 1), "the first image again").toBe(0n);
});

test("keeps the square still, and says so, when the system asks for reduced motion", async ({ page }) => {
  await trackAudio(page);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("./?muted");
  await expect(page.getByText(STILL)).toBeVisible();
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  const reference = await squareReference();
  // An image's duration, in seconds: the clock moves by one between the samples.
  const image = SQUARE.rate[1] / SQUARE.rate[0];
  let time = -Infinity;
  for (let sample = 0; sample < 5; sample += 1) {
    // The clock one image on, never a sleep: polled until it moved.
    let now = await squareNow(page, NAMES.still);
    await expect
      .poll(async () => {
        now = await squareNow(page, NAMES.still);
        return now.time ?? time;
      }, "the clock one image on")
      .toBeGreaterThanOrEqual(time + image);
    expect(shownImage(reference, now.pixels, 0n, 1), "the first image, whatever the clock").toBe(0n);
    time = now.time ?? time;
  }
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
  // The system stops asking: the square sweeps with the sound, following its clock.
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await expect(page.getByText(SWEEPING)).toBeVisible();
  await followsTheClock(page, reference);
});

/**
 * The engines that report their audio clock rounded to 1 ms from {@link COARSE_CLOCK_FROM}
 * on, as `src/audio-clock.ts` and `spec/limitations.md` document: Firefox only. Below it,
 * and in every other engine, the clock counts whole render quanta. Whether a clock counts
 * quanta between milliseconds shows only where a quantum is not a whole number of
 * milliseconds: at the boundary a quantum lasts exactly 1 ms, so there the test checks whole
 * quanta only; the highest rate of the matrix below it (96 kHz, 4/3 ms a quantum) shows
 * every engine, Firefox included, uncoarsened.
 */
const COARSENS: Readonly<Record<Engine, boolean>> = { chromium: false, firefox: true, webkit: false };

/** The highest rate of the matrix below the boundary, where no engine coarsens its clock. */
const BELOW_COARSE = Math.max(...SAMPLE_RATES.filter((each) => each < COARSE_CLOCK_FROM));

for (const rate of [BELOW_COARSE, COARSE_CLOCK_FROM, ...SAMPLE_RATES.filter((each) => each > COARSE_CLOCK_FROM)]) {
  test(`reads the audio clock at ${String(rate)} Hz as documented, and the square follows it`, async ({ page, browserName }) => {
    await trackAudio(page, rate);
    await page.goto("./?muted");
    await page.getByRole("button", { name: "Start" }).click();
    await expect(page.getByRole("status")).toHaveText("Playing");
    await expect(page.getByTestId("rate")).toHaveText(`${String(rate)} Hz`);
    const times = await page.evaluate(clockSamples, { count: 40, apart: 7 });
    /**
     * Whether `value` is a whole number, to the rounding of a time in binary64. A time is N
     * quanta's, reported rounded to binary64, then multiplied (by rate, then divided by 128;
     * or by 1000), three roundings of at most 2⁻⁵³ of a value below 2¹⁷ (43 s of quanta at
     * 384 kHz, 131 s of milliseconds, far more than the test reads): within about
     * 2¹⁷ × 3 × 2⁻⁵³ ≈ 4.4e-11 of a whole number. The smallest fraction to tell apart from
     * one is 1/3 (a quantum at 384 kHz lasts 1/3 ms): 1e-6 lies between, and holds while a
     * quantum in milliseconds has a denominator below 10⁶.
     */
    const whole = (value: number): boolean => Math.abs(value - Math.round(value)) < 1e-6;
    const quanta = times.every((time) => whole((time * rate) / RENDER_QUANTUM));
    const milliseconds = times.every((time) => whole(time * 1000));
    if (COARSENS[browserName] && rate >= COARSE_CLOCK_FROM) {
      expect(milliseconds, `every time a whole millisecond: ${times.join(", ")}`).toBe(true);
    } else {
      expect(quanta, `every time whole render quanta: ${times.join(", ")}`).toBe(true);
      // Off the boundary a quantum is no whole number of milliseconds: a clock not coarsened
      // shows times between milliseconds; at the boundary, whole quanta are whole milliseconds.
      expect(milliseconds, `some time between milliseconds: ${times.join(", ")}`).toBe(rate === COARSE_CLOCK_FROM);
    }
    await followsTheClock(page, await squareReference());
  });
}

/**
 * What Playwright writes of an error the page throws, before its message, in each browser:
 * its call's name, then the error's own only where the browser's stack starts with it
 * (Firefox's does not).
 */
const EVALUATED = { chromium: "page.evaluate: Error: ", firefox: "page.evaluate: ", webkit: "page.evaluate: Error: " } as const;

test("fails to read a stopped audio clock with the readings taken and the context's state, never waits for the timeout", async ({ page, browserName }) => {
  await trackAudio(page);
  await page.goto("./?muted");
  await page.getByRole("button", { name: "Start" }).click();
  await expect(page.getByRole("status")).toHaveText("Playing");
  await page.getByRole("button", { name: "Stop" }).click();
  await expect(page.getByRole("status")).toHaveText("Stopped");
  // The page says "Stopped" before it closes its context, and Firefox reports the close
  // only once its audio thread has done it (a null sink on Linux takes a render quantum or
  // more: one reading there, CI 2026-11-24): the clock is read once the context is closed.
  await expect
    .poll(
      () =>
        page.evaluate(() => {
          const audio: unknown = Reflect.get(window, "audio");
          return audio instanceof AudioContext ? audio.state : null;
        }),
      "the context closed",
    )
    .toBe("closed");
  const refused: unknown = await page.evaluate(clockSamples, { count: 3, apart: 1 }).catch((error: unknown) => error);
  // The first line whole; any after it is the browser's stack, its own words and the lines
  // Playwright evaluates the function on, which the code does not decide.
  expect(refused instanceof Error ? refused.message.split("\n", 1) : refused).toStrictEqual([`${EVALUATED[browserName]}0 of 3 readings in 12 tries, the context closed: []`]);
});

/**
 * The display corpus (`conformance/visual/display.json`, which `visual-cli bless` writes),
 * read by the one strict reader every TypeScript test shares: each pixel's four values as
 * bits, and the four bytes the native encoding gives them.
 */
function corpus(): { readonly bits: number[]; readonly bytes: number[] } {
  const { values, bytes } = displayCorpus(readFileSync(new URL("../../../conformance/visual/display.json", import.meta.url), "utf8"));
  return { bits: Array.from(new Uint32Array(values.buffer, values.byteOffset, values.length)), bytes: Array.from(bytes) };
}

/** The byte the GPU's output holds before the dispatch: a pixel the shader leaves unwritten shows it, never a zero a new buffer holds. */
const SENTINEL = 0xa5;

test("encodes the display corpus on the browser's GPU to the native bytes, every pixel", async ({ page, browserName }) => {
  // The library's display shader, compiled by this browser's own WGSL compiler, over values
  // no square holds (translucent, NaN, infinities, subnormals, negatives, above 1): every
  // path of the encoding, which the square shown reaches only opaque.
  await page.goto("./?muted");
  const reference = await squareReference();
  const { bits, bytes } = corpus();
  const pixels = bits.length / 4;
  const layout = { usage: BUFFER, params: Array.from(displayParams(pixels)), groups: displayGroups(pixels), bindings: DISPLAY_BINDINGS, pixelBytes: BYTES.displayPixel, filters: ERROR_FILTERS };
  // The corpus ends inside a workgroup, whose last invocations must write nothing: a shader
  // whose bound stopped a pixel early would leave the last pixel's sentinel bytes, which
  // its expected bytes are not.
  expect(pixels % WORKGROUPS.display, "a partial last workgroup").not.toBe(0);
  expect(bytes.slice(-4).every((byte) => byte === SENTINEL), "the last pixel's bytes are not the sentinel").toBe(false);
  const encoded = await page.evaluate(encodeOnGpu, { shader: reference.shader("display"), thresholds: Array.from(reference.thresholds()), bits, layout, sentinel: SENTINEL });
  // What this engine's GPU gives on this platform, exactly, as recorded.
  expect(typeof encoded === "string" ? encoded : "an adapter").toBe(gpuOf(browserName));
  if (typeof encoded === "string") {
    return;
  }
  expect(encoded).toHaveLength(bytes.length);
  const first = encoded.findIndex((byte, at) => byte !== bytes[at]);
  const pixel = Math.floor(first / 4);
  expect(first, `pixel ${String(pixel)}: values ${bits.slice(pixel * 4, pixel * 4 + 4).map((word) => word.toString(16)).join(" ")}, bytes ${encoded.slice(pixel * 4, pixel * 4 + 4).join(" ")} for ${bytes.slice(pixel * 4, pixel * 4 + 4).join(" ")}`).toBe(-1);
});

/**
 * Where the hand-made engine of {@link replacingEngine} says it rendered: the start of the
 * room no body of a hand-made module writes or keeps (`FREE_ADDRESS` to `FREE_END`), whose
 * memory is zeros, silence; the test asserts it aligned for a binary64 sample, the widest the
 * page reads, and the samples of every channel within the room.
 */
const SILENT_BLOCK = FREE_ADDRESS;

/** How many channels the hand-made engine of the replaced-samples tests renders: see {@link replacingEngine}. */
const OUTPUTS = 4;

/**
 * A hand-made engine module (`@poyetik/audio-wasm/testing/hand-made`) that loads any patch
 * and renders silence, one frame at a time (`engine_block_size`'s default answer, 1) on each
 * of its `outputs` channels (`engine_channels`), from {@link SILENT_BLOCK}, while its output
 * stage reports one more replaced sample at each read of its report, on channel `channel`
 * (counted from 0), as a defect of a box would make it, which no real box does yet (#24 step
 * 280); or, `saturated`, a report of the count past which the engine counts no further
 * (`MAX_REPLACED_COUNT`) at every read. Given channel 1 of 4 channels, every plausible
 * misreading of the page shows another number than the right one, "channel 2": the channel
 * count or the last channel counted from 1 (4), the last channel counted from 0 (3), the raw
 * channel (1).
 */
function replacingEngine(channel: number, outputs: number, saturated?: "saturated"): Buffer {
  const report = saturated === undefined ? { countingReport: [7, 0, channel] as const } : { report: [MAX_REPLACED_COUNT, 7, 0, channel] as const };
  const functions = engineFunctions({ engine_process: { i32: SILENT_BLOCK }, engine_replaced: report, engine_channels: { i32: outputs } });
  return Buffer.from(handMadeBytes({ memory: true, functions }));
}

/**
 * Records in the page each state the live region of replaced samples (`data-testid=replaced`)
 * comes to, in order: what a screen reader is given to announce, by element as well as by text,
 * so that a region or a paragraph replaced by an equal one, which a screen reader announces
 * anew or not at all, is a new state. Each state is `r<n>:<child>:<text>`: the region's
 * ordinal (`r1` for the first element seen as the region), its first child's tag and ordinal
 * (`p1`) or `-` when it has none, then its text. The record lives in the document: a
 * navigation or a reload after the first `goto` starts it afresh, so a test that navigates
 * again records only the new document. Beside it, under `noticed`, each text the paragraph
 * right after the region comes to while the region holds one, the notice of the count, in
 * order: every report the page showed, however briefly, which no poll of the page can promise
 * to see.
 */
async function recordTheLiveRegion(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const said: string[] = [];
    Reflect.set(window, "said", said);
    const noticed: string[] = [];
    Reflect.set(window, "noticed", noticed);
    const ordinals = new WeakMap<Element, number>();
    const counts = new Map<string, number>();
    const named = (element: Element, kind: string): string => {
      let ordinal = ordinals.get(element);
      if (ordinal === undefined) {
        ordinal = (counts.get(kind) ?? 0) + 1;
        counts.set(kind, ordinal);
        ordinals.set(element, ordinal);
      }
      return `${kind}${String(ordinal)}`;
    };
    new MutationObserver(() => {
      const region = document.querySelector("[data-testid=replaced]");
      if (region !== null) {
        const child = region.firstElementChild;
        const state = `${named(region, "r")}:${child === null ? "-" : named(child, child.localName)}:${region.textContent}`;
        if (said.at(-1) !== state) {
          said.push(state);
        }
        const notice = child === null ? "" : (region.nextElementSibling?.textContent ?? "");
        if (notice !== "" && noticed.at(-1) !== notice) {
          noticed.push(notice);
        }
      }
    }).observe(document, { subtree: true, childList: true, characterData: true });
  });
}

/**
 * The notice of replaced samples {@link replacingEngine} on channel 2 makes the page show, as
 * an anchored pattern: opening with `prefix` ("So far" while it plays, "At least" once
 * stopped), then the count `count` matches, captured (any digits grouped by commas unless
 * given), each word of the sentence typed once here, then `end`, a pattern (a period, unless given: the
 * saturated count's clause); for the count "1", the sentence of one sample, which is no first
 * of several.
 */
function noticePattern(prefix: "So far" | "At least", count = "[\\d,]+", end = "\\."): RegExp {
  const [noun, where] = count === "1" ? ["sample", "on"] : ["samples", "the first on"];
  return new RegExp(`^${prefix} (${count}) invalid ${noun} \\(not a number, or infinite\\), ${where} channel 2 \\(channels counted from 1\\)${end}$`, "u");
}

/**
 * The count of replaced samples the notice says while it plays, the paragraph right after
 * the live region, waiting for that paragraph.
 * @throws {Error} naming the text, when the paragraph holds no count in the sentence of
 * {@link noticePattern}.
 */
async function saidCount(page: Page): Promise<number> {
  const text = await page.getByTestId("replaced").locator("xpath=following-sibling::*[1]").textContent();
  const count = noticePattern("So far").exec(text ?? "")?.[1] ?? noticePattern("So far", "1").exec(text ?? "")?.[1];
  if (count === undefined) {
    throw new Error(`the notice says no count: ${JSON.stringify(text)}`);
  }
  return Number(count.replaceAll(",", ""));
}

/** A report of replaced samples the notice showed: the count it says, and the audio clock, in seconds, once it showed it. */
interface Report {
  /** The count the notice says. */
  readonly count: number;
  /** The page's audio clock read after the count: the report had come by then. */
  readonly at: number;
}

/**
 * The wall time, in milliseconds, a wait for a report may take: a guard against an audio clock
 * that stops only, since {@link byTheAudioClock} fails first, by the audio clock, on a report
 * that does not come while it runs. A test that waits on it sets its own timeout from it
 * ({@link reportsTimeout}), so that the guard, not the tool's timeout, names a stopped clock.
 */
const HANG_GUARD = 30_000;

/**
 * Playwright's own timeout of a test, 30 s, which every other test of this file keeps: the
 * share of a test's time that waits on no report, added to its reports' guards.
 */
const UNREPORTED_TIME = 30_000;

/** The timeout of a test that waits for `reports` reports, each under {@link HANG_GUARD}. */
function reportsTimeout(reports: number): number {
  return reports * HANG_GUARD + UNREPORTED_TIME;
}

/** The sample rate of the page's audio context. Needs {@link trackAudio}. */
async function sampleRate(page: Page): Promise<number> {
  return page.evaluate(() => Number(Reflect.get(Object(Reflect.get(window, "audio")), "sampleRate")));
}

/**
 * Waits until `came` holds, the audio clock bounding the wait: past `due` (in seconds of the
 * page's audio clock, when the output stage posts it at the latest), the page receives a report
 * after a delay the audio clock cannot bound, allowed one more `REPLACED_REPORT_SECONDS`; past
 * that, the wait fails, naming `what` and the audio time it waited. Returns the audio clock read
 * once `came` held. Needs {@link trackAudio}.
 */
async function byTheAudioClock(page: Page, what: string, came: () => Promise<boolean>, due: number): Promise<number> {
  const late = due + REPLACED_REPORT_SECONDS;
  let at = 0;
  let verdict = "pending";
  await expect
    .poll(
      async () => {
        const done = await came();
        at = await clockNow(page);
        if (done) {
          verdict = "came";
        } else if (at > late) {
          verdict = `no ${what} by ${at.toFixed(3)} s of audio, due by ${due.toFixed(3)} s and allowed REPLACED_REPORT_SECONDS (${String(REPLACED_REPORT_SECONDS)} s) more to come`;
        }
        return verdict;
      },
      { timeout: HANG_GUARD },
    )
    .not.toBe("pending");
  expect(verdict).toBe("came");
  return at;
}

/**
 * Waits for the first report of a start, the live region saying {@link REPLACED}: the output
 * stage tells the first replacement at once, and the hand-made engine replaces from its first
 * render quantum, so it posts the report by one render quantum after the clock read here.
 * Needs {@link trackAudio}.
 */
async function firstReport(page: Page): Promise<void> {
  const due = (await clockNow(page)) + RENDER_QUANTUM / (await sampleRate(page));
  await byTheAudioClock(page, "first report", async () => (await page.getByTestId("replaced").textContent()) === REPLACED, due);
}

/**
 * Waits for the next report after `last`: the output stage reports at most once per
 * `REPLACED_REPORT_SECONDS` of audio, so it posts the next report by `last.at` plus that
 * interval and one render quantum (`last.at` being no earlier than the last report's coming).
 * Needs {@link trackAudio}.
 */
async function nextReport(page: Page, last: Report): Promise<Report> {
  let count = last.count;
  const due = last.at + REPLACED_REPORT_SECONDS + RENDER_QUANTUM / (await sampleRate(page));
  const at = await byTheAudioClock(
    page,
    `report of more than ${String(last.count)}`,
    async () => {
      count = await saidCount(page);
      return count > last.count;
    },
    due,
  );
  return { count, at };
}

/**
 * Audits the report of replaced samples in the state the page is in: the sentence of the live
 * region and the notice after it each against the page at least 4.5:1 (WCAG 1.4.3), and axe
 * finding nothing.
 */
async function auditsTheReport(page: Page): Promise<void> {
  const region = page.getByTestId("replaced");
  for (const shown of [region.getByText(REPLACED), region.locator("xpath=following-sibling::*[1]")]) {
    const colors = await shown.evaluate((element) => ({ text: getComputedStyle(element).color, page: getComputedStyle(document.documentElement).backgroundColor }));
    expect(contrast(colors.text, colors.page)).toBeGreaterThanOrEqual(4.5);
  }
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
}

/** The count past which `grouped` writes a group separator, the notice then showing it. */
const GROUPED_FROM = 1000;

/**
 * How many reports {@link nextReport} may wait for until the count reaches
 * {@link GROUPED_FROM}: the hand-made engine adds one replaced sample at each read of its
 * report, one a render quantum, so each report, `REPLACED_REPORT_SECONDS` after the last, adds
 * at least that many quanta at the lowest rate the matrix tests.
 */
const REPORTS_TO_GROUPED = Math.ceil(GROUPED_FROM / ((Math.min(...SAMPLE_RATES) * REPLACED_REPORT_SECONDS) / RENDER_QUANTUM));

test("says once per start that the engine replaced invalid samples, the count beside it growing unannounced", async ({ page, browserName }) => {
  // The first report, every report to the grouped count, and the restart's.
  test.setTimeout(reportsTimeout(REPORTS_TO_GROUPED + 2));
  expect(SILENT_BLOCK % Float64Array.BYTES_PER_ELEMENT).toBe(0);
  expect(SILENT_BLOCK + OUTPUTS * Float64Array.BYTES_PER_ELEMENT).toBeLessThanOrEqual(FREE_END);
  // Each module the page fetches for its engine is the hand-made one, counted as served.
  let served = 0;
  await page.route("**/engine-128*.wasm", (route) => {
    served += 1;
    return route.fulfill({ status: 200, contentType: "application/wasm", body: replacingEngine(1, OUTPUTS) });
  });
  await recordTheLiveRegion(page);
  await trackAudio(page);
  await page.goto("./?muted");
  // Before the start: nothing served yet, and the recorder running, the region empty.
  await expect(page.getByTestId("replaced")).toHaveText("");
  expect([served, await recorded(page, "said")]).toStrictEqual([0, ["r1:-:"]]);
  // The recorder first shown to see what the test asserts absent after: a paragraph replaced
  // by an equal one, then the region itself, each a new state though its text is the same;
  // the page's own region put back, empty, as it was. Each change waits for the recorder's
  // microtask, queued before its own, so that each is recorded apart.
  await page.getByTestId("replaced").evaluate(async (region) => {
    const recordedApart = (): Promise<void> => new Promise((resolve) => {
      queueMicrotask(resolve);
    });
    const paragraph = document.createElement("p");
    paragraph.textContent = "x";
    region.append(paragraph);
    await recordedApart();
    const equal = paragraph.cloneNode(true);
    paragraph.replaceWith(equal);
    await recordedApart();
    region.replaceChildren();
    await recordedApart();
    const copy = region.cloneNode(true);
    region.replaceWith(copy);
    await recordedApart();
    copy.parentNode?.replaceChild(region, copy);
    await recordedApart();
  });
  const control = ["r1:-:", "r1:p1:x", "r1:p2:x", "r1:-:", "r2:-:", "r1:-:"];
  expect(await recorded(page, "said")).toStrictEqual(control);
  // The notice beside it recorded too while the region held the control's paragraph: the
  // element after the region, whatever the page shows there before a report.
  const beside = await page.getByTestId("replaced").locator("xpath=following-sibling::*[1]").textContent();
  expect(await recorded(page, "noticed")).toStrictEqual([beside]);
  // Played by the keyboard: the focus stays on the button through every report, as a user
  // who acts by the keyboard needs it to.
  const button = page.getByRole("button", { name: /^(?:Start|Stop)$/u });
  await tabTo(page, button, browserName);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status")).toHaveText("Playing");
  expect(served, "the hand-made module was served").toBe(1);
  await firstReport(page);
  await expect(button).toBeFocused();
  // The count beside it, outside every live region, grows while the tone plays, each report
  // coming in its time by the audio clock, until its digits are grouped, in English whatever the
  // browser's locale.
  let report: Report = { count: await saidCount(page), at: await clockNow(page) };
  for (let waited = 0; waited < REPORTS_TO_GROUPED && report.count < GROUPED_FROM; waited += 1) {
    report = await nextReport(page, report);
  }
  expect(report.count).toBeGreaterThanOrEqual(GROUPED_FROM);
  const notice = page.getByText(noticePattern("So far", "\\d{1,3}(?:,\\d{3})+"));
  await expect(notice).toHaveCount(1);
  expect(await notice.evaluate((element, regions) => element.closest(regions)?.outerHTML ?? null, LIVE_REGIONS)).toBeNull();
  // Every report shown, in order: the first, of one sample, in its own sentence, then the others.
  const noticed = (await recorded(page, "noticed")).slice(1).map((text) => String(text));
  const told = noticed.map((text) => (noticePattern("So far", "1").test(text) ? "one" : noticePattern("So far").test(text) ? "more" : text));
  expect(told).toStrictEqual(["one", ...noticed.slice(1).map(() => "more")]);
  await auditsTheReport(page);
  // Announced once: one region, one paragraph, kept while the count grew.
  expect(await recorded(page, "said")).toStrictEqual([...control, `r1:p3:${REPLACED}`]);
  await expect(button).toBeFocused();
  // Stopped, the count is a lower bound, and nothing more is announced.
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status")).toHaveText("Stopped");
  await expect(button).toBeFocused();
  await expect(page.getByText(noticePattern("At least"))).toHaveCount(1);
  await auditsTheReport(page);
  expect(await recorded(page, "said")).toStrictEqual([...control, `r1:p3:${REPLACED}`]);
  // Started again: the last start's report forgotten, the sentence announced once more.
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status")).toHaveText("Playing");
  // The second start compiles the module the first fetched: none served again (observed in
  // every browser project, 2026-12-12).
  expect(served, "the hand-made module was served once, for both starts").toBe(1);
  await firstReport(page);
  await expect(button).toBeFocused();
  await auditsTheReport(page);
  // Read at once: the recorder's microtask ran in the task that changed the region, before
  // the report was seen.
  expect(await recorded(page, "said")).toStrictEqual([...control, `r1:p3:${REPLACED}`, "r1:-:", `r1:p4:${REPLACED}`]);
});

/** The schedules of the fade test: the player's stops, and a cheat its measure must see. */
type FadeSchedule = "stop after the fade in" | "stop during the fade in" | "stop during the fade in, from the full level";

/** What one schedule rendered: the largest change from one sample to the next, the peak, the last sample and the level at the stop. */
interface Faded {
  /** The sample rate, in hertz. */
  readonly rate: number;
  /** The schedule rendered. */
  readonly schedule: FadeSchedule;
  /** The largest change from one sample to the next, the first from silence included. */
  readonly largest: number;
  /** The largest sample. */
  readonly peak: number;
  /** The last sample. */
  readonly last: number;
  /** The level the stop falls from. */
  readonly stopLevel: number;
  /**
   * The clock where the fade in and the stop were scheduled, read in the callbacks of the
   * suspended rendering; none without `suspend`, where both are scheduled before rendering.
   */
  readonly scheduledAt: readonly [number, number] | null;
}

/**
 * Renders, on a blank page, a constant 1 through a gain the player's own fades drive
 * (`rise`, `fall`, `at`: riseOn, fallOn and levelAt, their source given to the page, and the
 * page's reader of the clock, `clock`: audioTime), on an
 * OfflineAudioContext at each of `rates`: the fade in at the start of the third render
 * quantum, then the stop of each schedule, each scheduled where the clock is, at a render
 * quantum the rendering is suspended at, as the player schedules it live. Without `suspend`,
 * both scheduled before rendering: the stop after the fade in, where the player schedules the
 * same, and the cheat, which steps there too, so that the measure is shown to see a step.
 */
async function renderFades(
  args: { readonly rates: readonly number[]; readonly level: number; readonly fade: number; readonly quantum: number },
  rise: (gain: AudioParam, rise: Rise) => void,
  fall: (gain: AudioParam, start: number, from: number, end: number) => void,
  at: (rise: Rise, time: number) => number,
  clock: (context: BaseAudioContext) => number | undefined,
): Promise<Faded[]> {
  const { rates, level, fade, quantum } = args;
  const suspends = typeof OfflineAudioContext.prototype.suspend === "function";
  const schedules: FadeSchedule[] = suspends ? ["stop after the fade in", "stop during the fade in", "stop during the fade in, from the full level"] : ["stop after the fade in", "stop during the fade in, from the full level"];
  const results: Faded[] = [];
  for (const rate of rates) {
    for (const schedule of schedules) {
      const quanta = (frames: number): number => Math.ceil(frames / quantum) * quantum;
      const start = (2 * quantum) / rate;
      const stop = schedule === "stop after the fade in" ? (quanta((start + fade) * rate) + 2 * quantum) / rate : start + (Math.max(1, Math.floor((0.4 * fade * rate) / quantum)) * quantum) / rate;
      const context = new OfflineAudioContext(1, quanta((stop + fade) * rate) + 4 * quantum, rate);
      const source = new ConstantSourceNode(context, { offset: 1 });
      const gain = new GainNode(context, { gain: 0 });
      source.connect(gain).connect(context.destination);
      source.start();
      const faded: Rise = { start, end: start + fade, level };
      const stopLevel = schedule === "stop during the fade in, from the full level" ? level : at(faded, stop);
      const clocks: number[] = [];
      if (suspends) {
        void context.suspend(start).then(async () => {
          clocks.push(clock(context) ?? Number.NaN);
          rise(gain.gain, faded);
          await context.resume();
        });
        void context.suspend(stop).then(async () => {
          clocks.push(clock(context) ?? Number.NaN);
          fall(gain.gain, stop, stopLevel, stop + fade);
          await context.resume();
        });
      } else {
        rise(gain.gain, faded);
        fall(gain.gain, stop, stopLevel, stop + fade);
      }
      const samples = (await context.startRendering()).getChannelData(0);
      let largest = 0;
      let peak = 0;
      let previous = 0;
      for (const sample of samples) {
        largest = Math.max(largest, Math.abs(sample - previous));
        peak = Math.max(peak, sample);
        previous = sample;
      }
      const [risen = Number.NaN, stopped = Number.NaN] = clocks;
      results.push({ rate, schedule, largest, peak, last: previous, stopLevel, scheduledAt: suspends ? [risen, stopped] : null });
    }
  }
  return results;
}

/**
 * Whether each engine's OfflineAudioContext can suspend its rendering (`suspend`), which the
 * fade test needs to schedule a stop during the fade in as the player does live; Firefox
 * cannot (observed 2026-12-19), so there only the stop after the fade in is measured, a
 * limit `spec/limitations.md` records.
 */
const SUSPENDS: Readonly<Record<Engine, boolean>> = { chromium: true, firefox: false, webkit: true };

test("fades in and out without a step, at every sample rate, as the player schedules its fades", async ({ page, browserName }) => {
  const rates = [...SAMPLE_RATES];
  const results = await page.evaluate<Faded[]>(
    `(${Function.prototype.toString.call(renderFades)})(${JSON.stringify({ rates, level: GAIN, fade: FADE, quantum: RENDER_QUANTUM })}, ${Function.prototype.toString.call(riseOn)}, ${Function.prototype.toString.call(fallOn)}, ${Function.prototype.toString.call(levelAt)}, ${Function.prototype.toString.call(audioTime)})`,
  );
  const schedules: FadeSchedule[] = SUSPENDS[browserName] ? ["stop after the fade in", "stop during the fade in", "stop during the fade in, from the full level"] : ["stop after the fade in", "stop during the fade in, from the full level"];
  expect(results.map(({ rate, schedule }) => `${String(rate)} ${schedule}`)).toStrictEqual(rates.flatMap((rate) => schedules.map((schedule) => `${String(rate)} ${schedule}`)));
  for (const { rate, schedule, largest, peak, last, stopLevel, scheduledAt } of results) {
    // A linear ramp to GAIN over FADE moves GAIN / (FADE × rate) a sample, and a fall from a
    // lower level less. A browser evaluates a ramp in binary32: at worst incrementally, one
    // rounding per sample accumulated over a render quantum and started afresh at the next
    // (WebKit's steps pass one ramp step only at quantum boundaries, by up to 1.55e-7 at
    // 22.05 kHz; Chromium's by up to 1.3e-8; measured 2026-12-19), each rounding at most half
    // an ulp of a level at most GAIN, itself at most GAIN × 2^-24: RENDER_QUANTUM × GAIN ×
    // 2^-24 a sample, twice that between two samples. A step is any change past that bound:
    // the cheat, a stop from the full level during the fade in, steps by the difference of the
    // levels, as its assertion computes.
    const bound = GAIN / (FADE * rate) + 2 * RENDER_QUANTUM * GAIN * 2 ** -24;
    const at = `${String(rate)} Hz, ${schedule}`;
    // Each was scheduled where the clock was, exactly at the render quantum the player's
    // schedule names (the third, then the stop's), as the player schedules it live.
    if (SUSPENDS[browserName]) {
      const stopFrames = schedule === "stop after the fade in" ? Math.ceil(((2 * RENDER_QUANTUM) / rate + FADE) * rate / RENDER_QUANTUM) * RENDER_QUANTUM + 2 * RENDER_QUANTUM : 2 * RENDER_QUANTUM + Math.max(1, Math.floor((0.4 * FADE * rate) / RENDER_QUANTUM)) * RENDER_QUANTUM;
      expect(scheduledAt, at).toStrictEqual([(2 * RENDER_QUANTUM) / rate, stopFrames / rate]);
    } else {
      expect(scheduledAt, at).toBeNull();
    }
    if (schedule === "stop during the fade in, from the full level") {
      expect(largest, at).toBeGreaterThanOrEqual(GAIN - levelAt({ start: 0, end: FADE, level: GAIN }, Math.max(1, Math.floor((0.4 * FADE * rate) / RENDER_QUANTUM)) * (RENDER_QUANTUM / rate)) - bound);
    } else {
      expect(largest, at).toBeLessThanOrEqual(bound);
    }
    // The fade happened: it reached the level of its stop, and ended silent.
    expect(Math.abs(peak - stopLevel), at).toBeLessThanOrEqual(bound);
    expect(last, at).toBe(0);
  }
});
