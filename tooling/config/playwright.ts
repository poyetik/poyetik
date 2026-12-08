// Helpers of the Playwright configurations of every package that runs end-to-end tests:
// measured and mutated here, once, where each configuration only calls them.
import { createServer, type Server } from "node:net";
import { oneLine } from "./one-line.ts";

/** Listens on a port `host` gives (any free one), then stops: resolves with that port, or rejects with what listening failed with. */
export type ListenOnce = (host: string) => Promise<number>;

/** The largest TCP port: ports are 16-bit numbers, and 0 asks the system for any. */
const LARGEST_PORT = 65_535;

/**
 * The TCP port `text` names, from the environment `variable`: a whole number from 1 to
 * 65535, written in decimal digits with no sign, no leading zero, no space and no exponent.
 * @throws {RangeError} for any other text, quoted as one escaped line.
 */
export function portIn(variable: string, text: string): number {
  const port = /^[1-9][0-9]{0,4}$/u.test(text) ? Number(text) : Number.NaN;
  if (!(port <= LARGEST_PORT)) {
    throw new RangeError(`${variable} must be a port, a whole number from 1 to ${String(LARGEST_PORT)}, not "${oneLine(text)}"`);
  }
  return port;
}

/**
 * Listens once on a port the system gives on `host`, through `create` (Node's TCP
 * servers by default): the {@link ListenOnce} of a real run.
 */
export function systemPort(host: string, create: () => Server = createServer): Promise<number> {
  return new Promise<number>((resolve, reject) => {
    const server = create();
    server.on("error", reject);
    server.listen(0, host, () => {
      // A TCP server's address is an object with its port.
      const given = Number(Reflect.get(Object(server.address()), "port"));
      server.close(() => {
        resolve(given);
      });
    });
  });
}

/**
 * A free port on `host` for this run, so that two runs (two worktrees, two packages) never
 * share a server: the one in the environment `variable` when it is set (by an earlier call,
 * or by whoever runs the tests), otherwise one `listen` finds on `host` (the system's, by
 * default), written there. So the main process of Playwright chooses it once, and its
 * workers and the server it starts read the same.
 * @throws {RangeError} when `variable` holds anything but a port from 1 to 65535, or
 * `listen` gives one ({@link portIn}).
 * @throws {Error} what listening on `host` failed with (an address of another machine).
 */
export async function freePort(variable: string, host: string, listen: ListenOnce = systemPort): Promise<number> {
  const chosen = process.env[variable];
  if (chosen !== undefined) {
    return portIn(variable, chosen);
  }
  const given = await listen(host);
  const port = portIn(variable, String(given));
  process.env[variable] = String(port);
  return port;
}

/**
 * The `index`-th of `values`, taken in turn (index modulo their count): so that the
 * projects of a configuration spread over the values of the test matrix (time zones,
 * locales) instead of running at the machine's.
 */
export function inTurn<T>(values: readonly [T, ...T[]], index: number): T {
  return values.reduce((chosen, value, at) => (at === index % values.length ? value : chosen), values[0]);
}

/**
 * The time zone and the locale a browser of the end-to-end tests has when no project sets
 * them: the CI runner's time zone and Playwright's default locale. A project emulating
 * either could not be seen to take effect there, so no project takes them.
 */
export const UNEMULATED = { timezoneId: "UTC", locale: "en-US" } as const;

/**
 * The time zone and the locale of the `index`-th project of a configuration, each taken in
 * turn from the test matrix's `timeZones` and `locales` without {@link UNEMULATED}'s, so
 * that the projects spread over the matrix and every one of them is seen to emulate both.
 * @throws {RangeError} when either list holds no other value.
 */
export function emulation(timeZones: readonly string[], locales: readonly string[], index: number): { timezoneId: string; locale: string } {
  const [zone, ...zones] = timeZones.filter((value) => value !== UNEMULATED.timezoneId);
  const [tag, ...tags] = locales.filter((value) => value !== UNEMULATED.locale);
  if (zone === undefined || tag === undefined) {
    throw new RangeError(`the test matrix needs a time zone other than ${UNEMULATED.timezoneId} and a locale other than ${UNEMULATED.locale}`);
  }
  return { timezoneId: inTurn([zone, ...zones], index), locale: inTurn([tag, ...tags], index) };
}

/**
 * The settings every package's Playwright configuration shares: a focused test fails the
 * run, nothing is retried, one line per test, and one browser at a time. On an idle
 * machine, macOS slows down background processes, and browsers run in parallel then timed
 * out at random (live captures, clicks); serial runs passed every time, idle or not.
 */
export const SHARED = { forbidOnly: true, retries: 0, reporter: "list", workers: 1 } as const;
