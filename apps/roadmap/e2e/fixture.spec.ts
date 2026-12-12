// The page built from the fixture board (e2e/fixture-board.json, astro.fixture.config.mjs):
// every rendering branch of a column is reached and audited here, whatever board.json holds,
// so that a data-only change of the board never decides which branch a test runs.
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import type { ColumnId } from "../src/lib/board.ts";
import type { StepsLayout } from "../src/lib/view.ts";
import { channels, contrast } from "./contrast.ts";
import { columnsInTabOrder, tabTo } from "./keyboard.ts";

/** The port of the fixture page's preview, chosen by playwright.config.ts. */
const PORT = process.env["ROADMAP_E2E_FIXTURE_PORT"];
if (PORT === undefined) {
  throw new Error("ROADMAP_E2E_FIXTURE_PORT is not set: run through playwright.config.ts");
}

test.use({ baseURL: `http://localhost:${PORT}/` });

/** The states a column renders in today, listed by hand from Board.astro, each with the fixture column that holds it. */
const STATES: Readonly<Record<"empty" | "all-shown" | "with-more", ColumnId>> = { empty: "later", "all-shown": "doing", "with-more": "done" };

/** Opens the fixture page and checks that it is the fixture's, before anything depends on it. */
async function openFixture(page: Page): Promise<void> {
  await page.goto("./");
  // Written as literals, the facts of e2e/fixture-board.json.
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Fixture");
  await expect(page.locator('[data-tally="done"]')).toHaveText("· 7 Done");
}

test("serves the fixture board, every column state among its columns", async ({ page }) => {
  await openFixture(page);
  await expect(page.locator(`[data-column="${STATES.empty}"] .empty`)).toHaveText("Nothing yet");
  await expect(page.locator(`[data-column="${STATES["all-shown"]}"] details.more`)).toHaveCount(0);
  await expect(page.locator(`[data-column="${STATES["with-more"]}"] details.more`)).toHaveCount(1);
});

test("shows five Done cards, the others behind Show all, named as the user sees it", async ({ page }) => {
  await openFixture(page);
  const section = page.locator(`[data-column="${STATES["with-more"]}"]`);
  const visible = section.locator(".card:visible");
  const toggle = section.locator("details.more > summary");
  const [closed, open] = [toggle.locator(".when-closed"), toggle.locator(".when-open")];
  await expect(visible).toHaveCount(5);
  await expect(toggle).toHaveAccessibleName("Show all 7");
  await expect(closed).toBeVisible();
  await expect(open).toBeHidden();
  expect(await open.evaluate((element) => getComputedStyle(element).display)).toBe("none");
  // Axe in the closed state.
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
  await toggle.click();
  await expect(toggle).toHaveAccessibleName("Show fewer");
  await expect(open).toBeVisible();
  await expect(closed).toBeHidden();
  expect(await closed.evaluate((element) => getComputedStyle(element).display)).toBe("none");
  await expect(visible).toHaveCount(7);
  // Most recent first: the fixture's cards were finished on days 1 to 7.
  expect(await visible.evaluateAll((cards) => cards.map((card) => card.getAttribute("data-id")))).toStrictEqual(["9", "8", "7", "6", "5", "4", "3"]);
  // Axe in the open state.
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
});

test("draws a visible focus ring on Show all", async ({ page }) => {
  await openFixture(page);
  const summary = page.locator("details.more > summary");
  await tabTo(page, summary);
  const ring = await summary.evaluate((element) => {
    const style = getComputedStyle(element);
    return { style: style.outlineStyle, width: style.outlineWidth, color: style.outlineColor, background: getComputedStyle(document.body).backgroundColor };
  });
  expect(ring.style).toBe("solid");
  expect(Number.parseFloat(ring.width)).toBeGreaterThanOrEqual(2);
  expect(contrast(channels(ring.color), channels(ring.background))).toBeGreaterThanOrEqual(3);
});

test("shows the progress of an In progress card on its closed line", async ({ page }) => {
  await openFixture(page);
  const card = page.locator(`[data-column="doing"] [data-id="2"]`);
  const summary = card.locator("details.card-toggle > summary");
  await expect(card.locator("details.card-toggle")).not.toHaveAttribute("open", "");
  await expect(summary.locator(".progress")).toBeVisible();
  await expect(summary).toHaveAccessibleName("Work under way Steps 2 of 4");
  // Beside the title, on its one line.
  const [title, progress] = await Promise.all([summary.locator("h3").boundingBox(), summary.locator(".progress").boundingBox()]);
  expect(Math.abs((title?.y ?? 0) + (title?.height ?? 0) - ((progress?.y ?? 0) + (progress?.height ?? 0)))).toBeLessThan(4);
  // Open, the card shows its progress once, in its steps' toggle.
  await summary.click();
  await expect(card.locator("details.card-toggle")).toHaveAttribute("open", "");
  await expect(summary.locator(".progress")).toBeHidden();
  await expect(card.locator("details.steps-toggle > summary")).toContainText("Steps 2 of 4");
});

test("names a card by its title alone, its marker apart, closed and open, and its steps as a list", async ({ page }) => {
  await openFixture(page);
  const card = page.locator(`[data-id="1"]`);
  const summary = card.locator("details.card-toggle > summary");
  await expect(summary).toHaveAccessibleName("A card without description or milestone");
  await summary.click();
  await expect(summary).toHaveAccessibleName("A card without description or milestone");
  // Without description or milestone: neither is rendered.
  await expect(card.locator("p")).toHaveCount(0);
  await expect(card.locator(".milestone")).toHaveCount(0);
  const doing = page.locator(`[data-id="2"]`);
  await doing.locator("details.card-toggle > summary").click();
  await doing.locator("details.steps-toggle > summary").click();
  await expect(doing.getByRole("list", { name: "Steps" })).toBeVisible();
  await expect(doing.locator("ol.steps")).toHaveAccessibleName("Steps");
});

test("groups a card's steps by review block, each list named by its heading, and says once what ends a block", async ({ page }) => {
  await openFixture(page);
  const card = page.locator(`[data-column="doing"] [data-id="10"]`);
  await card.locator("details.card-toggle > summary").click();
  await card.locator("details.steps-toggle > summary").click();
  // Written as literals, the facts of the fixture's card #10.
  await expect(card.locator(".block h4")).toHaveText(["Block 1: steps 1 and 3 Done", "Block 2: step 2", "Not in a block"]);
  for (const [name, steps] of [
    ["Block 1: steps 1 and 3 Done", ["Block one, first step Done", "Block one, a later step Done"]],
    ["Block 2: step 2", ["Block two, only step In progress"]],
    ["Not in a block", ["A step in no block yet"]],
  ] as const) {
    await expect(card.getByRole("list", { name, exact: true }).getByRole("listitem")).toHaveText(steps);
  }
  expect(await card.locator(".steps .step").evaluateAll((items) => items.map((item) => item.getAttribute("value")))).toStrictEqual(["1", "3", "2", "4"]);
  // The numbers are shown: each item a list item with a decimal marker, as the page's stylesheet says.
  expect(
    await card.locator(".steps .step").evaluateAll((items) =>
      items.map((item) => {
        const style = getComputedStyle(item);
        return `${style.display} ${style.listStyleType}`;
      }),
    ),
  ).toStrictEqual(["list-item decimal", "list-item decimal", "list-item decimal", "list-item decimal"]);
  await expect(card.locator(".block-end")).toHaveText(["Each block ends with a deep review, its decided fixes, and a pull request whose full check is green."]);
  // No landmark per block: the card's column is a region, the card holds none. Read on the column, not
  // the whole page: in Playwright's Firefox (1.65), its aria engine over the whole page, then axe, crash
  // the page's process (a snapshot of the body, then axe, crashes it alone), where neither crashes it
  // alone and the page runs no script of its own.
  await expect(page.locator('[data-column="doing"]')).toHaveRole("region");
  await expect(card.getByRole("region")).toHaveCount(0);
  expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
});

/** The fixture card that holds each layout of a card's steps: a layout added to the view's type does not compile without one. */
const STEP_STATES: Readonly<Record<StepsLayout, number>> = { "one-list": 11, "in-blocks": 10 };

/** Opens the card `id` and its steps, on the fixture page. */
async function openSteps(page: Page, id: number): Promise<void> {
  const card = page.locator(`[data-id="${String(id)}"]`);
  await card.locator("details.card-toggle > summary").click();
  await card.locator("details.steps-toggle > summary").click();
  await expect(card.locator("details.steps-toggle")).toHaveAttribute("open", "");
}

for (const [state, id] of Object.entries(STEP_STATES)) {
  test(`audits a card's steps shown ${state === "one-list" ? "as one list, in no block" : "in review blocks"}`, async ({ page }) => {
    await openFixture(page);
    await openSteps(page, id);
    const card = page.locator(`[data-id="${String(id)}"]`);
    // Written as literals, the facts of the fixture's cards #11 and #10.
    await expect(card.locator(".block")).toHaveCount(state === "one-list" ? 0 : 3);
    await expect(card.locator(".steps .step")).toHaveCount(state === "one-list" ? 101 : 4);
    expect((await new AxeBuilder({ page }).analyze()).violations).toStrictEqual([]);
  });
}

/**
 * The step items of the card `cardId` whose marker reaches past the card's left border, each
 * as "<number>: <marker's left> < <border's inner edge>". Each marker is measured as the
 * browser draws it: its text ("100. ") in the item's font, set right against the item's start.
 * Run in the page.
 */
function overflowingMarkers(elements: Element[], cardId: string): string[] {
  const box = document.querySelector(`[data-id="${cardId}"]`);
  if (box === null) {
    return ["no card"];
  }
  const inner = box.getBoundingClientRect().left + Number.parseFloat(getComputedStyle(box).borderLeftWidth);
  return elements.flatMap((element) => {
    const number = element.getAttribute("value") ?? "";
    const probe = document.createElement("span");
    probe.style.font = getComputedStyle(element).font;
    probe.style.whiteSpace = "pre";
    probe.style.position = "absolute";
    probe.textContent = `${number}. `;
    document.body.append(probe);
    const width = probe.getBoundingClientRect().width;
    probe.remove();
    const left = element.getBoundingClientRect().left - width;
    return left < inner ? [`${number}: ${String(left)} < ${String(inner)}`] : [];
  });
}

test("shows a step number of three digits clear of its card's border", async ({ page }) => {
  await openFixture(page);
  const id = String(STEP_STATES["one-list"]);
  await openSteps(page, STEP_STATES["one-list"]);
  const items = page.locator(`[data-id="${id}"] .steps .step`);
  // Written as literals: the fixture's card #11 holds 101 steps, the last two numbered in three digits.
  expect(await items.nth(99).getAttribute("value")).toBe("100");
  expect(await items.nth(100).getAttribute("value")).toBe("101");
  expect(await items.evaluateAll(overflowingMarkers, id)).toStrictEqual([]);
  // The positive control: the list's room taken away, the measure sees the long markers reach past the border.
  await page.locator(`[data-id="${id}"] ol.steps`).evaluate((list) => {
    if (list instanceof HTMLElement) {
      list.style.setProperty("padding-left", "0");
    }
  });
  const reaching = await items.evaluateAll(overflowingMarkers, id);
  expect(reaching.map((line) => line.split(":")[0]).slice(-2)).toStrictEqual(["100", "101"]);
});

// The widths of a phone and of a narrow window, and the widest at which the columns stack
// (index.astro's `max-width: 900px`), each below the four-column layout.
for (const width of [390, 700, 900]) {
  test(`reaches the columns with Tab in the order they are seen at ${String(width)} px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 });
    await openFixture(page);
    // Seen: from top to bottom, then left to right.
    const seen = await page.locator("[data-column]").evaluateAll((columns) =>
      columns
        .map((column) => ({ id: column.getAttribute("data-column") ?? "", box: column.getBoundingClientRect() }))
        .sort((one, other) => (one.box.top === other.box.top ? one.box.left - other.box.left : one.box.top - other.box.top))
        .map((column) => column.id),
    );
    expect(seen).toStrictEqual(["later", "next", "doing", "done"]);
    // The fixture's Later column is empty, so Tab reaches no element in it.
    expect(await columnsInTabOrder(page)).toStrictEqual(["next", "doing", "done"]);
  });
}

test("names the progress summary as a region, Progress", async ({ page }) => {
  await openFixture(page);
  await expect(page.locator("section.summary")).toHaveAccessibleName("Progress");
  await expect(page.locator("section.summary")).toHaveRole("region");
});
