/** Settings of the playground. */

/** Gain before the speakers: a full-scale sine is loud. About -12 dB. */
export const GAIN = 0.25;

/**
 * Duration kept for the oscilloscope and the measurements, in seconds: 85 ms at every
 * sample rate. With a 10 ms window, a rising crossing to trigger on is found for every
 * period up to 75 ms (13.4 Hz and above). The frequency, measured over at least three
 * periods, is shown at every phase from about 47.1 Hz (47.13 Hz at 8 kHz: four periods in
 * the history after its first sample; tested), and never at 35.29 Hz (three periods per
 * history) or below.
 */
export const HISTORY_SECONDS = 0.085;

/**
 * Duration of the fade in and out, in seconds: 20 ms, a whole cycle down to 50 Hz. Starting
 * or stopping a sine at full level is a step, heard as a click; the fades ramp the gain
 * linearly instead, so that it never steps: the end-to-end fade test renders the player's
 * own fades in each browser at every sample rate and bounds every change from one sample to
 * the next by one ramp step, GAIN / (FADE × rate), and the binary32 rounding it derives
 * (Firefox measured without a stop during the fade in, spec/limitations.md). How short a
 * fade is still heard as a click is not measured.
 */
export const FADE = 0.02;

/**
 * The square shown with the sound: images of 320 × 180 pixels (16:9; rendering and encoding
 * one in WebAssembly took about 0.5 ms on an Apple M2 Pro, measured 2026-11-19, a few
 * percent of a repaint; slower devices are not measured yet, roadmap #18 step 7) at 60
 * images a second, a side of 0.6 of the
 * height (39 322 / 65 536), one sweep every two seconds: slow enough to follow, fast
 * enough to see it move with the sound.
 */
export const SQUARE = { width: 320, height: 180, rate: [60, 1], side: 39_322, cycle: [2, 1] } as const;
