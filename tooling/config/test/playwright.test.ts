import { Server } from "node:net";
import { afterEach, expect, test, vi } from "vitest";
import { emulation, freePort, inTurn, portIn, SHARED, systemPort, UNEMULATED } from "../playwright.ts";

/** The variable these tests choose a port in: one no real run uses. */
const VARIABLE = "POYETIK_CONFIG_TEST_PORT";

afterEach(() => {
  vi.unstubAllEnvs();
});

/** Whether `value` is the callback a listen takes last: a function, which Node calls with no argument. */
function isCallback(value: unknown): value is () => void {
  return typeof value === "function";
}

/**
 * A TCP server that never touches the network, built on Node's own: listening calls back
 * at once with the port `given`, or emits `failure` instead; it records what it was asked.
 */
class FakeServer extends Server {
  /** The port and host each listen asked for, and whether the server was closed. */
  readonly asked: (readonly [unknown, unknown])[] = [];
  /** Whether close was called. */
  closed = false;
  /** The port the fake system gives. */
  readonly #given: number;
  /** What listening fails with, if anything. */
  readonly #failure: Error | undefined;

  constructor(given: number, failure?: Error) {
    super();
    this.#given = given;
    this.#failure = failure;
  }

  /** Records the port and host, then listens (calls back) or fails (emits `error`, which someone must listen for, as on a real server). */
  override listen(...args: unknown[]): this {
    const [port, host, done] = args;
    this.asked.push([port, host]);
    if (this.#failure === undefined) {
      if (isCallback(done)) {
        done();
      }
    } else if (this.listenerCount("error") === 0) {
      // A real server's error that no one listens for ends the process: never a rejection.
      throw new Error("an error event no one listens for");
    } else {
      this.emit("error", this.#failure);
    }
    return this;
  }

  /** The port given, as a listening TCP server says it. */
  override address(): { port: number; family: string; address: string } {
    return { port: this.#given, family: "IPv4", address: "127.0.0.1" };
  }

  /** Records the close, then calls back. */
  override close(done?: (error?: Error) => void): this {
    this.closed = true;
    done?.();
    return this;
  }
}

test("keeps the port already chosen, never listening", async () => {
  vi.stubEnv(VARIABLE, "4321");
  const listen = vi.fn(() => Promise.resolve(9));
  expect(await freePort(VARIABLE, "localhost", listen)).toBe(4321);
  expect(process.env[VARIABLE]).toBe("4321");
  expect(listen).not.toHaveBeenCalled();
});

test.each(["1", "80", "4321", "65535"])("reads %s as a port", (text) => {
  expect(portIn(VARIABLE, text)).toBe(Number(text));
});

test.each([
  ["", ""],
  ["0", "0"],
  ["65536", "65536"],
  ["100000", "100000"],
  ["-1", "-1"],
  ["+80", "+80"],
  ["080", "080"],
  [" 80", " 80"],
  ["80 ", "80 "],
  ["8e1", "8e1"],
  ["0x50", "0x50"],
  ["80.0", "80.0"],
  ["port", "port"],
  ["80\n81", "80\\u{a}81"],
  ["\u001b[31m80", "\\u{1b}[31m80"],
])("refuses %j in the variable, quoting it escaped, before listening", async (text, quoted) => {
  const error = new RangeError(`${VARIABLE} must be a port, a whole number from 1 to 65535, not "${quoted}"`);
  expect(() => portIn(VARIABLE, text)).toThrow(error);
  vi.stubEnv(VARIABLE, text);
  const listen = vi.fn(() => Promise.resolve(4321));
  await expect(freePort(VARIABLE, "localhost", listen)).rejects.toThrow(error);
  expect(listen).not.toHaveBeenCalled();
  expect(process.env[VARIABLE]).toBe(text);
});

test("chooses the port the listener finds on the host, and writes it for the workers", async () => {
  vi.stubEnv(VARIABLE, undefined);
  const listen = vi.fn((_host: string) => Promise.resolve(4567));
  expect(await freePort(VARIABLE, "::1", listen)).toBe(4567);
  expect(listen.mock.calls).toStrictEqual([["::1"]]);
  expect(process.env[VARIABLE]).toBe("4567");
  // The same again, from the environment, without listening again.
  expect(await freePort(VARIABLE, "::1", listen)).toBe(4567);
  expect(listen).toHaveBeenCalledTimes(1);
});

test.each([0, 65_536, 1.5, Number.NaN])("refuses a port %d the listener gives, choosing nothing", async (given) => {
  vi.stubEnv(VARIABLE, undefined);
  await expect(freePort(VARIABLE, "localhost", () => Promise.resolve(given))).rejects.toThrow(
    new RangeError(`${VARIABLE} must be a port, a whole number from 1 to 65535, not "${String(given)}"`),
  );
  expect(process.env[VARIABLE]).toBeUndefined();
});

test("fails with what listening failed with, choosing nothing", async () => {
  vi.stubEnv(VARIABLE, undefined);
  const failure = new Error("listen EADDRNOTAVAIL: address not available 192.0.2.1");
  await expect(freePort(VARIABLE, "192.0.2.1", () => Promise.reject(failure))).rejects.toThrow(failure);
  expect(process.env[VARIABLE]).toBeUndefined();
});

test("listens on any port of the host, then closes before giving the port", async () => {
  const server = new FakeServer(5432);
  expect(await systemPort("::1", () => server)).toBe(5432);
  expect(server.asked).toStrictEqual([[0, "::1"]]);
  expect(server.closed).toBe(true);
});

test("rejects with the error of the listen, never closing a server that does not listen", async () => {
  const failure = new Error("listen EADDRNOTAVAIL: address not available 192.0.2.1");
  const server = new FakeServer(5432, failure);
  await expect(systemPort("192.0.2.1", () => server)).rejects.toThrow(failure);
  expect(server.closed).toBe(false);
});

test("has its fake server refuse a failure no one listens for, as a real one ends the process", () => {
  const server = new FakeServer(5432, new Error("listen EADDRINUSE"));
  expect(() => server.listen(0, "127.0.0.1")).toThrow(new Error("an error event no one listens for"));
});

test("listens with Node's TCP servers by default, on the loopback address every host has", async () => {
  const port = await systemPort("127.0.0.1");
  expect(portIn(VARIABLE, String(port))).toBe(port);
});

test("takes the values in turn", () => {
  const values = ["a", "b", "c"] as const;
  expect([0, 1, 2, 3, 4, 5, 7].map((index) => inTurn(values, index))).toStrictEqual(["a", "b", "c", "a", "b", "c", "b"]);
  expect(inTurn(["only"], 5)).toBe("only");
});

test("names the unemulated time zone and locale as the CI runner and Playwright have them", () => {
  expect(UNEMULATED).toStrictEqual({ timezoneId: "UTC", locale: "en-US" });
});

test("emulates in turn a time zone and a locale of the matrix, never the unemulated ones", () => {
  const zones = ["UTC", "Pacific/Kiritimati", "America/Adak"];
  const locales = ["ar-EG", "en-US", "de-DE", "ja-JP"];
  expect([0, 1, 2, 3, 4].map((index) => emulation(zones, locales, index))).toStrictEqual([
    { timezoneId: "Pacific/Kiritimati", locale: "ar-EG" },
    { timezoneId: "America/Adak", locale: "de-DE" },
    { timezoneId: "Pacific/Kiritimati", locale: "ja-JP" },
    { timezoneId: "America/Adak", locale: "ar-EG" },
    { timezoneId: "Pacific/Kiritimati", locale: "de-DE" },
  ]);
});

test("refuses a matrix with no time zone or no locale but the unemulated ones", () => {
  const refusal = new RangeError("the test matrix needs a time zone other than UTC and a locale other than en-US");
  expect(() => emulation(["UTC"], ["de-DE"], 0)).toThrow(refusal);
  expect(() => emulation(["America/Adak"], ["en-US"], 0)).toThrow(refusal);
  expect(() => emulation([], ["de-DE"], 0)).toThrow(refusal);
  expect(() => emulation(["America/Adak"], [], 0)).toThrow(refusal);
  // One value besides is enough.
  expect(emulation(["UTC", "America/Adak"], ["en-US", "de-DE"], 1)).toStrictEqual({ timezoneId: "America/Adak", locale: "de-DE" });
});

test("shares one browser at a time, no retry, no focused test and one line per test", () => {
  expect(SHARED).toStrictEqual({ forbidOnly: true, retries: 0, reporter: "list", workers: 1 });
});
