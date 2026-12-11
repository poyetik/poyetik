// Keyboard helpers for the end-to-end tests: targets are reached the way a keyboard user
// reaches them. The focus ring is measured with contrast.ts.
import { expect, type Locator, type Page } from "@playwright/test";

/** More Tab presses than the page has focusable elements: a target not reached by then never will be. */
const MAX_TABS = 100;

/**
 * The key that moves the focus to every focusable element, links included. WebKit on macOS moves
 * Tab between form controls only and reaches links with Option+Tab, as Safari does unless its
 * "Press Tab to highlight each item on a webpage" setting is on (Apple's Safari settings; observed
 * 2026-12-11 with Playwright's WebKit on this Mac: Tab never reached a tally's link). WebKitGTK, which
 * CI runs, is not observed to need it, so the variant is chosen by the browser and the platform.
 */
function focusKey(page: Page): string {
  const name = page.context().browser()?.browserType().name();
  return name === "webkit" && process.platform === "darwin" ? "Alt+Tab" : "Tab";
}

/** Focuses `target` by pressing Tab (Option+Tab in WebKit on macOS) from the start of the page, as a keyboard user would, and fails if it never reaches it. */
export async function tabTo(page: Page, target: Locator): Promise<void> {
  await page.locator("body").focus();
  const key = focusKey(page);
  for (let presses = 0; presses < MAX_TABS; presses += 1) {
    await page.keyboard.press(key);
    if (await target.evaluate((element) => element === document.activeElement)) {
      await expect(target).toBeFocused();
      return;
    }
  }
  throw new Error(`Tab never reached the target within ${String(MAX_TABS)} presses`);
}

/**
 * The columns (`data-column`) in the order Tab first reaches an element of each, pressing Tab
 * from the start of the page until the focus leaves the last element or MAX_TABS presses.
 */
export async function columnsInTabOrder(page: Page): Promise<string[]> {
  await page.locator("body").focus();
  const key = focusKey(page);
  const order: string[] = [];
  for (let presses = 0; presses < MAX_TABS; presses += 1) {
    await page.keyboard.press(key);
    const column = await page.evaluate(() => (document.activeElement === document.body ? null : (document.activeElement?.closest("[data-column]")?.getAttribute("data-column") ?? "")));
    if (column === null) {
      return order;
    }
    if (column !== "" && order.at(-1) !== column) {
      order.push(column);
    }
  }
  throw new Error(`Tab never left the page within ${String(MAX_TABS)} presses`);
}
