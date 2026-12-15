import { defineConfig, devices } from "@playwright/test";
import { emulation, freePort, SHARED } from "@poyetik/config/playwright";
import { LOCALES, TIME_ZONES } from "./test/matrix.ts";

/** Port of the preview server for this run, shared by the main process and the workers through `ROADMAP_E2E_PORT`. */
const PORT = await freePort("ROADMAP_E2E_PORT", "localhost");
/** Root URL of the preview server: the base URL of every test and the address Playwright waits on before starting. */
const BASE_URL = `http://localhost:${String(PORT)}/`;
/** Port of the preview of the page built from the fixture board (e2e/fixture.spec.ts reads it through `ROADMAP_E2E_FIXTURE_PORT`). */
const FIXTURE_PORT = await freePort("ROADMAP_E2E_FIXTURE_PORT", "localhost");
/** Port of the preview of the page built from the fixture board and a second board (e2e/extra.spec.ts reads it through `ROADMAP_E2E_EXTRA_PORT`). */
const EXTRA_PORT = await freePort("ROADMAP_E2E_EXTRA_PORT", "localhost");

// The page is tested on all three engines, Chromium, Firefox and Playwright's WebKit, at desktop
// and iPhone sizes; Playwright's WebKit is not Safari (#18 step 5).
export default defineConfig({
  testDir: "e2e",
  // One browser at a time (`SHARED`'s `workers`), as the playground's and the engine package's
  // suites run: Playwright reads no variable for its workers, so a run capped to a number of
  // threads (`XTASK_JOBS`, which caps the commands whose tools read its width variables) stays
  // within any cap only this way.
  ...SHARED,
  use: { baseURL: BASE_URL },
  // Started in order: the first builds the page, the fixture page and the page of two boards,
  // then serves the page; the second and third serve the other two, built by then.
  webServer: [
    {
      // `env -u`: the page the checks build is the public board alone, whatever the shell exports
      // (e2e/board.spec.ts, "whatever the shell exports").
      command: `env -u ROADMAP_EXTRA_BOARD pnpm build && ASTRO_TELEMETRY_DISABLED=1 astro build --config astro.fixture.config.mjs && ASTRO_TELEMETRY_DISABLED=1 astro build --config astro.extra.config.mjs && ASTRO_TELEMETRY_DISABLED=1 astro preview --port ${String(PORT)} --ignore-lock`,
      url: BASE_URL,
      reuseExistingServer: false,
    },
    {
      command: `ASTRO_TELEMETRY_DISABLED=1 astro preview --config astro.fixture.config.mjs --port ${String(FIXTURE_PORT)} --ignore-lock`,
      url: `http://localhost:${String(FIXTURE_PORT)}/`,
      reuseExistingServer: false,
    },
    {
      command: `ASTRO_TELEMETRY_DISABLED=1 astro preview --config astro.extra.config.mjs --port ${String(EXTRA_PORT)} --ignore-lock`,
      url: `http://localhost:${String(EXTRA_PORT)}/`,
      reuseExistingServer: false,
    },
  ],
  projects: [
    { name: "chromium", use: { ...devices["Desktop Chrome"], ...emulation(TIME_ZONES, LOCALES, 0) } },
    { name: "firefox", use: { ...devices["Desktop Firefox"], ...emulation(TIME_ZONES, LOCALES, 1) } },
    { name: "webkit", use: { ...devices["Desktop Safari"], ...emulation(TIME_ZONES, LOCALES, 2) } },
    { name: "mobile-webkit", use: { ...devices["iPhone 15"], ...emulation(TIME_ZONES, LOCALES, 3) } },
  ],
});
