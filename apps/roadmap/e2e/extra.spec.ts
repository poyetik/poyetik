// The page built from the fixture board and a second board (e2e/fixture-extra-board.json,
// astro.extra.config.mjs): each card says its origin, the second board's cards follow the
// board's, and the page is audited with every origin shown.
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import type { Origin } from "../src/lib/view.ts";
import { channels, contrast } from "./contrast.ts";

/** The port of the two-board page's preview, chosen by playwright.config.ts. */
const PORT = process.env["ROADMAP_E2E_EXTRA_PORT"];
if (PORT === undefined) {
  throw new Error("ROADMAP_E2E_EXTRA_PORT is not set: run through playwright.config.ts");
}

test.use({ baseURL: `http://localhost:${PORT}/` });

/** Opens the two-board page and checks that it is the fixture's with its second board, before anything depends on it. */
async function openExtra(page: Page): Promise<void> {
  await page.goto("./");
  // Written as literals, the facts of e2e/fixture-board.json and e2e/fixture-extra-board.json.
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Fixture");
  await expect(page.locator('[data-tally="done"]')).toHaveText("· 8 Done");
  await expect(page.locator('[data-tally="later"]')).toHaveText("1 Later");
}

/** A card of each origin the fixture holds, its badge's words and the card's title, as literals. */
const BADGES: Readonly<Record<Origin, { readonly label: string; readonly title: string }>> = {
  public: { label: "Public", title: "Work in review blocks" },
  extra: { label: "Extra", title: "A second board's card numbered as the first board's, its steps in a block" },
};

test("shows the second board's cards after the board's, its latest Done card first", async ({ page }) => {
  await openExtra(page);
  await expect(page.locator('[data-column="doing"] li.card')).toHaveCount(3);
  await expect(page.locator('[data-column="doing"] li.card').last()).toHaveAttribute("data-origin", "extra");
  await expect(page.locator('[data-column="done"] li.card').first()).toHaveAttribute("data-origin", "extra");
  await expect(page.locator('[data-column="done"] li.card').first().locator("h3")).toHaveText("A second board's latest Done card");
});

for (const origin of ["public", "extra"] as const) {
  test(`badges a card of origin ${origin} on its closed line, readable, and audits the page open on it`, async ({ page }) => {
    await openExtra(page);
    const { label, title } = BADGES[origin];
    const card = page.locator(`li.card[data-origin="${origin}"]`, { has: page.getByRole("heading", { name: title, exact: true }) });
    await expect(card).toHaveCount(1);
    const badge = card.locator("summary .origin");
    await expect(badge).toHaveText(label);
    await expect(badge).toBeVisible();
    const colors = await badge.evaluate((element) => {
      const background = element.closest(".card");
      return { color: getComputedStyle(element).color, background: background === null ? "" : getComputedStyle(background).backgroundColor };
    });
    expect(contrast(channels(colors.color), channels(colors.background))).toBeGreaterThanOrEqual(4.5);
    expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
    await card.locator("summary").first().click();
    await card.locator(".steps-toggle summary").click();
    expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
  });
}

test("gives the two boards' blocks of one card number ids of their own", async ({ page }) => {
  await openExtra(page);
  await expect(page.locator("#block-10-1")).toHaveCount(1);
  await expect(page.locator("#block-extra-10-1")).toHaveCount(1);
  await expect(page.locator('[data-origin="extra"] ol[aria-labelledby="block-extra-10-1"]')).toHaveCount(1);
});
