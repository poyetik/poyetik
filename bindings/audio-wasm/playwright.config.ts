import { defineConfig, devices } from "@playwright/test";
import { emulation, freePort, SHARED } from "@poyetik/config/playwright";
import { LOCALES, TIME_ZONES } from "./test/fixtures.ts";

/** The port of the static server for this run, shared with the workers through the environment. */
const PORT = await freePort("ENGINE_WASM_E2E_PORT", "localhost");
/** The base URL of the static server, ending with a slash. */
const BASE_URL = `http://localhost:${String(PORT)}/`;

// The engine runs in all three browser engines: Chromium, Firefox and Playwright's
// WebKit, at desktop and iPhone sizes; Playwright's WebKit is not Safari (#18 step 5).
// Chromium renders to a fake audio output, which runs the AudioContext normally without
// opening the sound card of the machine. Firefox and WebKit have no such option that keeps
// live audio running: they open the sound card, muted by the pages under test.
export default defineConfig({
  testDir: "e2e",
  ...SHARED,
  use: { baseURL: BASE_URL },
  // The test bench, started exactly as the README tells a person to start it.
  webServer: { command: "pnpm -s bench", url: `${BASE_URL}e2e/site/index.html`, reuseExistingServer: false },
  projects: [
    { name: "chromium", use: { ...devices["Desktop Chrome"], launchOptions: { args: ["--disable-audio-output"] }, ...emulation(TIME_ZONES, LOCALES, 0) } },
    { name: "firefox", use: { ...devices["Desktop Firefox"], ...emulation(TIME_ZONES, LOCALES, 1) } },
    { name: "webkit", use: { ...devices["Desktop Safari"], ...emulation(TIME_ZONES, LOCALES, 2) } },
    { name: "mobile-webkit", use: { ...devices["iPhone 15"], ...emulation(TIME_ZONES, LOCALES, 3) } },
  ],
});
