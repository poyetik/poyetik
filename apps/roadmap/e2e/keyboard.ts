// Keyboard helpers for the end-to-end tests: targets are reached the way a keyboard user
// reaches them. The focus ring is measured with contrast.ts.
import { expect, type Locator, type Page } from "@playwright/test";

/** More Tab presses than the page has focusable elements: a target not reached by then never will be. */
const MAX_TABS = 100;

/** Focuses `target` by pressing Tab from the start of the page, as a keyboard user would, and fails if Tab never reaches it. */
export async function tabTo(page: Page, target: Locator): Promise<void> {
  await page.locator("body").focus();
  for (let presses = 0; presses < MAX_TABS; presses += 1) {
    await page.keyboard.press("Tab");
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
  const order: string[] = [];
  for (let presses = 0; presses < MAX_TABS; presses += 1) {
    await page.keyboard.press("Tab");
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
