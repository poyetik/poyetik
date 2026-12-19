import { act, render, screen } from "@testing-library/react";
import type { JSX } from "react";
import { afterEach, describe, expect, test, vi } from "vitest";
import type { ScopeCanvas } from "../src/draw.ts";
import type { PlayerState, Signal } from "../src/player.ts";
import { dashMeans, HEIGHT, Oscilloscope, STOPPED_ANNOUNCED, STOPPED_DETAILS, STOPPED_LOGGED, stoppedMessage, WIDTH, WINDOW_SECONDS, animationFrames } from "../src/Oscilloscope.tsx";
import { expectedSineFrequency } from "./sine-frequency.ts";
import { manual } from "./schedule.ts";

/** A canvas counting the points drawn. */
function counter(): { canvas: ScopeCanvas; clears: number[][]; points: () => number } {
  let lines = 0;
  const clears: number[][] = [];
  const canvas: ScopeCanvas = {
    strokeStyle: "",
    lineWidth: 0,
    setTransform: () => undefined,
    clearRect: (...args) => clears.push(args),
    beginPath: () => undefined,
    moveTo: () => undefined,
    lineTo: () => {
      lines += 1;
    },
    stroke: () => undefined,
  };
  return { canvas, clears, points: () => lines };
}

/** A 1 kHz square wave sampled at 4 kHz, one second long. */
/** A 100 Hz square wave at 4 kHz (within the measured domain: a fortieth of the rate). */
const SQUARE: Signal = { samples: Float32Array.from({ length: 4000 }, (_empty, index) => (index % 40 < 20 ? 1 : -1)), rate: 4000 };

/**
 * In each state of the player: what a dash means while the oscilloscope runs, what it means
 * once it stopped, and what the page says then, so that the note and the message never
 * contradict each other (a sound said to play on while none plays).
 */
const NOTES: Readonly<Record<PlayerState["kind"], readonly [string, string, string]>> = {
  stopped: ["— means nothing to measure: no sound plays.", "— means nothing to measure: the oscilloscope stopped.", "Meanwhile, no sound plays. Reload the page; if it happens again, its details say what failed."],
  starting: ["— means nothing to measure: the sound is starting.", "— means nothing to measure: the oscilloscope stopped.", "Meanwhile, the sound is starting. Reload the page; if it happens again, its details say what failed."],
  playing: [
    "— means nothing to measure: no samples yet, or, for the frequency, no steady tone the oscilloscope can measure.",
    "— means nothing to measure: the oscilloscope stopped.",
    "Meanwhile, the sound plays on. Reload the page; if it happens again, its details say what failed.",
  ],
  suspended: ["— means nothing to measure: the sound is suspended.", "— means nothing to measure: the oscilloscope stopped.", "Meanwhile, the sound is suspended. Reload the page; if it happens again, its details say what failed."],
  resuming: ["— means nothing to measure: the sound is resuming.", "— means nothing to measure: the oscilloscope stopped.", "Meanwhile, the sound is resuming. Reload the page; if it happens again, its details say what failed."],
  stopping: ["— means nothing to measure: the sound is stopping.", "— means nothing to measure: the oscilloscope stopped.", "Meanwhile, the sound is stopping. Reload the page; if it happens again, its details say what failed."],
  failed: ["— means nothing to measure: the sound failed.", "— means nothing to measure: the oscilloscope stopped.", "Meanwhile, the sound failed. Reload the page; if it happens again, its details say what failed."],
  unsupported: [
    "— means nothing to measure: this browser cannot play the sound.",
    "— means nothing to measure: the oscilloscope stopped.",
    "Meanwhile, this browser cannot play the sound. Reload the page; if it happens again, its details say what failed.",
  ],
};

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("Oscilloscope", () => {
  test("says what a dash means under the readout, in each state of the player, and describes the canvas with it", () => {
    const { schedule } = manual();
    render(<Oscilloscope sound="playing" signal={() => undefined} context={() => null} schedule={schedule} />);
    const note = screen.getByText(NOTES.playing[0]);
    expect([note.tagName, note.previousElementSibling?.tagName]).toStrictEqual(["P", "DL"]);
    const described = (screen.getByRole("img").getAttribute("aria-describedby") ?? "").split(" ").map((id) => document.getElementById(id)?.tagName);
    expect(described, "the readout, then the note").toStrictEqual(["DL", "P"]);
  });


  test("shows dashes before the first frame", () => {
    const { schedule } = manual();
    render(<Oscilloscope sound="playing" signal={() => SQUARE} context={() => counter().canvas} schedule={schedule} />);
    expect(screen.getByTestId("frequency").textContent).toBe("—");
    expect(screen.getByTestId("peak").textContent).toBe("—");
    expect(screen.getByTestId("rate").textContent).toBe("—");
    expect(screen.getByRole("img", { name: "Waveform of the engine output" })).toHaveProperty("width", WIDTH);
    expect(screen.getByRole("img")).toHaveProperty("height", HEIGHT);
    expect(screen.getByRole("region", { name: "Oscilloscope" })).toBeDefined();
  });

  test("draws the signal and shows its measurements at every frame", () => {
    const { schedule, tick } = manual();
    const drawn = counter();
    render(<Oscilloscope sound="playing" signal={() => SQUARE} context={() => drawn.canvas} schedule={schedule} />);
    tick();
    expect(drawn.clears).toStrictEqual([[0, 0, WIDTH, HEIGHT]]);
    // The grid (3 lines), then 10 ms at 4 kHz = 40 samples: 39 segments.
    expect(drawn.points()).toBe(3 + 39);
    expect(screen.getByTestId("frequency").textContent).toBe("100.0 Hz");
    expect(screen.getByTestId("peak").textContent).toBe("0.0 dBFS");
    expect(screen.getByTestId("rate").textContent).toBe("4000 Hz");
    tick();
    expect(drawn.clears).toHaveLength(2);
  });

  test("draws only the grid and shows dashes with no signal", () => {
    const { schedule, tick } = manual();
    const drawn = counter();
    render(<Oscilloscope sound="playing" signal={() => undefined} context={() => drawn.canvas} schedule={schedule} />);
    tick();
    expect(drawn.points()).toBe(3);
    expect(screen.getByTestId("frequency").textContent).toBe("—");
    expect(screen.getByTestId("rate").textContent).toBe("—");
  });

  test("gives the canvas one backing pixel per device pixel", async () => {
    const { schedule, tick } = manual();
    let density = 2;
    render(<Oscilloscope sound="playing" signal={() => SQUARE} context={() => counter().canvas} schedule={schedule} density={() => density} />);
    const canvas = screen.getByRole("img");
    expect(canvas).toMatchObject({ width: WIDTH, height: HEIGHT });
    tick();
    // Not laid out in this test (width 0): taken at the scene size, at density 2.
    expect(canvas).toMatchObject({ width: 2 * WIDTH, height: 2 * HEIGHT });
    density = 3;
    tick();
    expect(canvas).toMatchObject({ width: 3 * WIDTH, height: 3 * HEIGHT });
    // At the same density, the canvas is left alone (resizing would clear it): its size is
    // observed, since the repaint also sets its `data-peak`.
    const resized: string[] = [];
    new MutationObserver((records) => {
      records.forEach((record) => resized.push(String(record.attributeName)));
    }).observe(canvas, { attributeFilter: ["width", "height"] });
    tick();
    await Promise.resolve();
    expect(resized).toStrictEqual([]);
    expect(canvas.getAttribute("aria-describedby")).toBe("scope-readout scope-note");
    expect([document.getElementById("scope-readout")?.tagName, document.getElementById("scope-note")?.tagName]).toStrictEqual(["DL", "P"]);
  });

  test("reads the density of the screen by default", () => {
    vi.stubGlobal("devicePixelRatio", 1.5);
    const { schedule, tick } = manual();
    render(<Oscilloscope sound="playing" signal={() => SQUARE} context={() => counter().canvas} schedule={schedule} />);
    tick();
    expect(screen.getByRole("img")).toMatchObject({ width: 1350, height: 450 });
  });

  test("still measures without a drawing context", () => {
    const { schedule, tick } = manual();
    render(<Oscilloscope sound="playing" signal={() => SQUARE} context={() => null} schedule={schedule} />);
    tick();
    expect(screen.getByTestId("peak").textContent).toBe("0.0 dBFS");
  });

  test("stops its frames when unmounted", () => {
    const { schedule, cancelled } = manual();
    const { unmount } = render(<Oscilloscope sound="playing" signal={() => SQUARE} context={() => null} schedule={schedule} />);
    const before = cancelled();
    unmount();
    expect(cancelled()).toBe(before + 1);
  });

  test("uses the 2D context of its canvas by default", () => {
    const getContext = vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
    const { schedule } = manual();
    render(<Oscilloscope sound="playing" signal={() => SQUARE} schedule={schedule} />);
    expect(getContext).toHaveBeenCalledWith("2d");
  });

  test("draws one frame and schedules none while inactive: nothing to show, nothing to repaint", () => {
    const { schedule, scheduled } = manual();
    const drawn = counter();
    render(<Oscilloscope sound="stopped" signal={() => undefined} context={() => drawn.canvas} schedule={schedule} />);
    expect(scheduled()).toBe(0);
    expect(drawn.clears).toStrictEqual([[0, 0, WIDTH, HEIGHT]]);
    expect(drawn.points()).toBe(3);
    expect(screen.getByTestId("frequency").textContent).toBe("—");
  });

  test("stops its frames when it becomes inactive, and starts them again when active", () => {
    const { schedule, tick, scheduled, cancelled } = manual();
    const drawn = counter();
    let signal: Signal | undefined = SQUARE;
    const view = (active: boolean): JSX.Element => <Oscilloscope sound={active ? "playing" : "stopped"} signal={() => signal} context={() => drawn.canvas} schedule={schedule} />;
    const { rerender } = render(view(true));
    tick();
    expect(screen.getByTestId("frequency").textContent).toBe("100.0 Hz");
    signal = undefined;
    rerender(view(false));
    expect(cancelled()).toBe(1);
    // The last frame, drawn at once: the dashes replace the stale measurements.
    expect(screen.getByTestId("frequency").textContent).toBe("—");
    expect(drawn.clears).toHaveLength(2);
    signal = SQUARE;
    rerender(view(true));
    expect(scheduled()).toBe(2);
    tick();
    expect(screen.getByTestId("frequency").textContent).toBe("100.0 Hz");
  });

  test("says once that it stopped when a repaint throws, logs it once, and repaints nothing more", () => {
    expect([STOPPED_DETAILS, STOPPED_LOGGED]).toStrictEqual([
      "What stopped the oscilloscope",
      "The oscilloscope stopped: ",
    ]);
    const logged = vi.spyOn(console, "error").mockImplementation(() => undefined);
    // A scheduler that keeps the repaint after it is cancelled: one already scheduled still runs.
    let repaint: (() => void) | undefined;
    let cancels = 0;
    const schedule = (each: () => void): (() => void) => {
      repaint = each;
      return () => {
        cancels += 1;
      };
    };
    let reads = 0;
    const signal = (): Signal => {
      reads += 1;
      if (reads === 2) {
        throw new Error("no samples");
      }
      return SQUARE;
    };
    render(<Oscilloscope sound="playing" signal={signal} context={() => counter().canvas} schedule={schedule} />);
    act(() => repaint?.());
    expect([screen.getByTestId("frequency").textContent, screen.queryByTestId("scope-stopped")]).toStrictEqual(["100.0 Hz", null]);
    act(() => repaint?.());
    expect(screen.getByTestId("scope-stopped").textContent).toBe(NOTES.playing[2]);
    expect(screen.getByText(STOPPED_DETAILS).tagName).toBe("SUMMARY");
    expect(screen.getByText("Error: no samples").tagName).toBe("CODE");
    expect([screen.getByTestId("frequency").textContent, screen.getByTestId("peak").textContent, screen.getByTestId("rate").textContent]).toStrictEqual(["—", "—", "—"]);
    expect(logged.mock.calls).toStrictEqual([[`${STOPPED_LOGGED}Error: no samples`]]);
    expect(cancels).toBe(1);
    act(() => repaint?.());
    expect([reads, logged.mock.calls.length]).toStrictEqual([2, 1]);
  });

  test("says that it stopped when its one drawing while inactive throws", () => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const { schedule, scheduled } = manual();
    render(
      <Oscilloscope
        sound="stopped"
        signal={() => {
          throw new TypeError("not a signal");
        }}
        context={() => counter().canvas}
        schedule={schedule}
      />,
    );
    expect(screen.getByTestId("scope-stopped").textContent).toBe(NOTES.stopped[2]);
    expect(screen.getByText("TypeError: not a signal").tagName).toBe("CODE");
    expect([logged.mock.calls, scheduled()]).toStrictEqual([[[`${STOPPED_LOGGED}TypeError: not a signal`]], 0]);
  });

  test("gives the canvas the exact linear peak of the samples it holds at every repaint, none without samples or once stopped", () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const { schedule, tick } = manual();
    // 0.8913 is no tenth of a decibel: its binary32 value, written whole.
    let current: Signal | undefined = { samples: new Float32Array([0.25, -0.8913, 0.5]), rate: 4000 };
    let throws = false;
    const signal = (): Signal | undefined => {
      if (throws) {
        throw new Error("no samples");
      }
      return current;
    };
    render(<Oscilloscope sound="playing" signal={signal} context={() => null} schedule={schedule} />);
    const cell = screen.getByRole("img");
    expect(cell.dataset["peak"]).toBeUndefined();
    act(tick);
    expect([cell.dataset["peak"], screen.getByTestId("peak").textContent]).toStrictEqual([String(Math.fround(0.8913)), "-1.0 dBFS"]);
    current = { samples: new Float32Array(), rate: 4000 };
    act(tick);
    expect(cell.dataset["peak"]).toBeUndefined();
    current = { samples: new Float32Array([-2]), rate: 4000 };
    act(tick);
    expect(cell.dataset["peak"]).toBe("2");
    current = undefined;
    act(tick);
    expect(cell.dataset["peak"]).toBeUndefined();
    current = { samples: new Float32Array([0.5]), rate: 4000 };
    act(tick);
    throws = true;
    act(tick);
    expect(cell.dataset["peak"]).toBeUndefined();
  });

  test("shows four periods and part of a fifth of the played sine", () => {
    expect(WINDOW_SECONDS).toBe(0.01);
    const periods = WINDOW_SECONDS * expectedSineFrequency();
    // Four whole periods, and a part of a fifth that is more than none.
    expect([Math.floor(periods), periods % 1 > 0]).toStrictEqual([4, true]);
    expect(WIDTH / HEIGHT).toBe(3);
  });
});

describe("animationFrames", () => {
  test("runs the frame before every repaint until cancelled", () => {
    const pending = new Map<number, FrameRequestCallback>();
    let next = 0;
    vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
      next += 1;
      pending.set(next, callback);
      return next;
    });
    vi.stubGlobal("cancelAnimationFrame", (id: number) => {
      pending.delete(id);
    });
    const run = (): void => {
      const [entry] = pending;
      if (entry !== undefined) {
        pending.delete(entry[0]);
        entry[1](0);
      }
    };
    let frames = 0;
    const cancel = animationFrames(() => {
      frames += 1;
    });
    expect(frames).toBe(0);
    run();
    run();
    expect(frames).toBe(2);
    expect([...pending.keys()]).toStrictEqual([3]);
    cancel();
    expect(pending.size).toBe(0);
  });

  test("is the default scheduler", () => {
    const request = vi.fn(() => 7);
    const cancel = vi.fn();
    vi.stubGlobal("requestAnimationFrame", request);
    vi.stubGlobal("cancelAnimationFrame", cancel);
    const { unmount } = render(<Oscilloscope sound="playing" signal={() => undefined} context={() => null} />);
    expect(request).toHaveBeenCalled();
    unmount();
    expect(cancel).toHaveBeenCalledWith(7);
  });
});

describe("the texts of each state", () => {
  test.each(Object.entries(NOTES))("words the note and the stopped message by what the sound does: %s", (kind, [running, stopped, message]) => {
    const sound = Object.keys(NOTES).find((key): key is PlayerState["kind"] => key === kind) ?? "stopped";
    expect([dashMeans(sound, false), dashMeans(sound, true), stoppedMessage(sound)]).toStrictEqual([running, stopped, message]);
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const { schedule, tick } = manual();
    // Running: the note of the state, the live region present and empty.
    const { unmount } = render(<Oscilloscope sound={sound} signal={() => undefined} context={() => null} schedule={schedule} />);
    const status = screen.getByTestId("scope-status");
    expect([screen.getByRole("img").nextElementSibling?.nextElementSibling?.textContent, status.getAttribute("aria-live"), status.textContent, screen.queryByRole("group")]).toStrictEqual([running, "polite", "", null]);
    unmount();
    // Stopped by a failing drawing: the note says so, the live region announces the stop, and the sentence after it says what the sound does, both styled as failures.
    render(
      <Oscilloscope
        sound={sound}
        signal={() => {
          throw new Error("x");
        }}
        context={() => null}
        schedule={schedule}
      />,
    );
    // Playing, the first drawing comes at the first repaint; in any other state, at once.
    act(tick);
    const failed = screen.getByTestId("scope-stopped");
    const announced = screen.getByTestId("scope-status");
    expect([screen.getByText(stopped).tagName, failed.textContent, failed.className, failed.parentElement?.getAttribute("aria-live"), failed.previousElementSibling === announced]).toStrictEqual(["P", message, "failure", null, true]);
    expect([announced.textContent, announced.getAttribute("aria-live"), announced.firstElementChild?.className]).toStrictEqual([STOPPED_ANNOUNCED, "polite", "failure"]);
  });

  test("announces the stop once: the live region keeps its words through every change of the sound, the sentence beside it following the sound", () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const failing = (): never => {
      throw new Error("x");
    };
    const { rerender } = render(<Oscilloscope sound="stopped" signal={failing} context={() => null} />);
    const seen = Object.keys(NOTES).flatMap((kind) => {
      const sound = Object.keys(NOTES).find((key): key is PlayerState["kind"] => key === kind) ?? "stopped";
      rerender(<Oscilloscope sound={sound} signal={failing} context={() => null} />);
      return [[screen.getByTestId("scope-status").textContent, screen.getByTestId("scope-stopped").textContent]];
    });
    expect(seen).toStrictEqual(Object.values(NOTES).map(([, , message]) => [STOPPED_ANNOUNCED, message]));
    expect(STOPPED_ANNOUNCED).toBe("The oscilloscope stopped after an error of the page.");
  });
});
