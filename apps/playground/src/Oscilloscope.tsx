/**
 * The live oscilloscope: a canvas redrawn every animation frame, outside React's
 * rendering, plus the measurements as text.
 *
 * It keeps moving when the system asks for reduced motion, on purpose (the maintainer's
 * decision, 2026-11-19): its trace is a measurement of the sound playing, not a decoration,
 * and it moves only while the user plays the sound, stopping with it (WCAG 2.2.2). The
 * square, an animation, stays still then.
 */

import { useEffect, useState, type JSX } from "react";
import { backingStore, drawScope, type ScopeCanvas } from "./draw.ts";
import { failure } from "./failure.ts";
import type { Signal } from "./player.ts";
import { NONE, formatFrequency, formatPeak, formatRate } from "./readout.ts";
import { scopeScene } from "./scope.ts";

/** Width of the canvas, in pixels (the page scales it). */
export const WIDTH = 900;

/** Height of the canvas, in pixels. */
export const HEIGHT = 300;

/** Duration shown across the canvas, in seconds: four periods and part of a fifth of the played sine (`SINE_FREQUENCY` of sine.ts; its test computes it). */
export const WINDOW_SECONDS = 0.01;

/** What the page says once a repaint failed, a defect of the page's own: the sound plays on. */
export const STOPPED = "The oscilloscope stopped after an error of the page; the sound plays on. Reload the page; if it happens again, its details say what failed.";

/** The summary of the details of a failed repaint. */
export const STOPPED_DETAILS = "What stopped the oscilloscope";

/** The prefix of the console error logged once a repaint failed, followed by its details. */
export const STOPPED_LOGGED = "The oscilloscope stopped: ";

/** The id of the measurements, which describe the canvas to assistive technologies. */
const READOUT = "scope-readout";

/** What a dash in the readout means: shown under it, so that "—" is never left to guess. */
export const DASH_MEANS = `${NONE} means nothing to measure: no sound yet, or, for the frequency, no steady tone the oscilloscope can measure.`;

/** Calls `repaint` before every repaint until the returned function is called. */
export function animationFrames(repaint: () => void): () => void {
  let id = 0;
  const loop = (): void => {
    repaint();
    id = requestAnimationFrame(loop);
  };
  id = requestAnimationFrame(loop);
  return () => {
    cancelAnimationFrame(id);
  };
}

/** The 2D context of a canvas. */
function context2d(canvas: HTMLCanvasElement): ScopeCanvas | null {
  return canvas.getContext("2d");
}

/** Properties of the oscilloscope. */
export interface OscilloscopeProps {
  /**
   * Whether there is something to show: while active, the canvas is drawn before every
   * repaint; inactive, it is drawn once (the grid and dashes) and nothing is repainted.
   */
  readonly active: boolean;
  /** The signal to show, read at every repaint. */
  readonly signal: () => Signal | undefined;
  /** Gets the drawing context of the canvas (replaceable in tests). */
  readonly context?: (canvas: HTMLCanvasElement) => ScopeCanvas | null;
  /** Schedules the repaints (replaceable in tests). */
  readonly schedule?: (repaint: () => void) => () => void;
  /** Device pixels per CSS pixel, read at every repaint (replaceable in tests). */
  readonly density?: () => number;
}

/** Device pixels per CSS pixel of this screen. */
function screenDensity(): number {
  return window.devicePixelRatio;
}

/**
 * Draws `current` (nothing: the grid only) on `canvas` through `drawing`, with one backing
 * pixel per device pixel for the size the canvas has now. The backing store is resized
 * only when that changes (resizing clears the canvas); the height follows the width.
 */
function paint(canvas: HTMLCanvasElement, drawing: ScopeCanvas, current: Signal | undefined, density: number): void {
  const store = backingStore(canvas.clientWidth, density, WIDTH, HEIGHT);
  if (canvas.width !== store.width) {
    canvas.width = store.width;
    canvas.height = store.height;
  }
  const samples = current?.samples ?? new Float32Array();
  const windowSamples = Math.round((current?.rate ?? 0) * WINDOW_SECONDS);
  drawScope(drawing, scopeScene(samples, windowSamples, WIDTH, HEIGHT), store);
}

/**
 * The oscilloscope and its measurements. While active, the canvas is redrawn at every
 * repaint without React; the measurements are React state, which only re-renders when their
 * text changes. While inactive, it is drawn once: a page with nothing playing repaints
 * nothing (a resize then scales the last drawing until the next start).
 */
export function Oscilloscope({ active, signal, context = context2d, schedule = animationFrames, density = screenDensity }: OscilloscopeProps): JSX.Element {
  const [canvas, setCanvas] = useState<HTMLCanvasElement | null>(null);
  const [frequency, setFrequency] = useState(NONE);
  const [level, setLevel] = useState(NONE);
  const [rate, setRate] = useState(NONE);
  // The details of the error that stopped the repaints, if one did: nothing repaints after.
  const [stopped, setStopped] = useState<string | undefined>(undefined);
  useEffect(() => {
    // Repaints start once the canvas exists (right after the first render), and never
    // after an error stopped them.
    if (canvas === null || stopped !== undefined) {
      return undefined;
    }
    const drawing = context(canvas);
    // Set at the first error, so that a repaint already scheduled before React removes this
    // effect does nothing.
    let failed = false;
    const repaint = (): void => {
      if (failed) {
        return;
      }
      try {
        const current = signal();
        if (drawing !== null) {
          paint(canvas, drawing, current, density());
        }
        setFrequency(formatFrequency(current));
        setLevel(formatPeak(current));
        setRate(formatRate(current));
      } catch (error) {
        // A defect of the page's own: said and logged once, never left to stop in silence.
        failed = true;
        const detail = failure(error);
        console.error(`${STOPPED_LOGGED}${detail}`);
        setFrequency(NONE);
        setLevel(NONE);
        setRate(NONE);
        setStopped(detail);
      }
    };
    if (!active) {
      repaint();
      return undefined;
    }
    return schedule(repaint);
  }, [active, canvas, stopped, signal, context, schedule, density]);
  return (
    <section aria-label="Oscilloscope">
      <canvas ref={setCanvas} width={WIDTH} height={HEIGHT} role="img" aria-label="Waveform of the engine output" aria-describedby={READOUT} />
      <dl id={READOUT}>
        <dt>Frequency</dt>
        <dd data-testid="frequency">{frequency}</dd>
        <dt>Sample peak (engine output)</dt>
        <dd data-testid="peak">{level}</dd>
        <dt>Sample rate</dt>
        <dd data-testid="rate">{rate}</dd>
      </dl>
      <p className="note">{DASH_MEANS}</p>
      {stopped === undefined ? null : (
        <>
          <p data-testid="scope-stopped">{STOPPED}</p>
          <details>
            <summary>{STOPPED_DETAILS}</summary>
            <code>{stopped}</code>
          </details>
        </>
      )}
    </section>
  );
}
