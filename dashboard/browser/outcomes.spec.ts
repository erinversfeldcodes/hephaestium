import { expect, test } from "@playwright/test";
import { checkAccessible, checkNoSideScroll, checkTheme } from "./checks";
import { eachThemeAndSize, origin, prepare } from "./pages";

// The outcomes page: each measure is shown with what is known and what is not, a grouping and a
// size are chosen from the keyboard and keep each other, and the wide table is held in its own
// box at every width and readable in each theme. Every control is also walked in pages.spec.ts.
eachThemeAndSize("the outcomes page", (theme) => {
  test("shows a row for each skill with its sample and its unknowns, held in its own box, and is readable", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open("/outcomes", "Tickets first run in the last 28 days");

    const table = page.getByRole("table", { name: "Outcomes by skill" });
    await expect(table.getByRole("row", { name: /^tdd/ })).toContainText("of 13 known, 1 unknown");
    await expect(table.getByRole("row", { name: /^refactor/ })).toContainText("of 0 known, 5 unknown");
    await expect(table.getByRole("columnheader", { name: "Later fixes" })).toBeVisible();

    // The table scrolls inside its own box, never the page, and the box is reached from the keyboard.
    await checkNoSideScroll(page);
    await page.locator(".table-scroll").focus();
    await expect(page.locator(".table-scroll")).toBeFocused();

    await checkTheme(page, theme.shows);
    await checkAccessible(page);
    expect(shown.answers.unanswered).toEqual([]);
  });

  test("says of each row how many tickets had a later fix and of what kind, never reads an unknown as none, and says where later fixes are read", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open("/outcomes", "Tickets first run in the last 28 days");

    const table = page.getByRole("table", { name: "Outcomes by skill" });
    const tdd = table.getByRole("row", { name: /^tdd/ });
    await expect(tdd).toContainText("3 of 12 known had one");
    await expect(tdd).toContainText("1 revert, 2 follow-up tickets, 1 fix by a person");
    await expect(tdd).toContainText("2 unknown");
    const refactor = table.getByRole("row", { name: /^refactor/ });
    await expect(refactor).toContainText("none known");
    await expect(refactor).toContainText("5 unknown");
    await expect(refactor).not.toContainText("0 of");
    await expect(page.getByText(/Later fixes are read for erinversfeldcodes\/gazebolang/)).toContainText("14 days after its merge");
    await expect(page.getByText("not measured")).toHaveCount(0);

    // The words are in the cell, held in the table's own box, and keep the contrast the theme asks for.
    await checkNoSideScroll(page);
    await checkTheme(page, theme.shows);
    await checkAccessible(page);
    expect(shown.answers.unanswered).toEqual([]);
  });

  test("says of each row the state of the base its tickets merged onto, an unknown base as unknown, and how many were left out for a red one", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open("/outcomes", "Tickets first run in the last 28 days");

    const table = page.getByRole("table", { name: "Outcomes by skill" });
    await expect(table.getByRole("columnheader", { name: "Base checks" })).toBeVisible();
    const tdd = table.getByRole("row", { name: /^tdd/ });
    await expect(tdd).toContainText("10 green, 1 red, 3 unknown");
    await expect(tdd).toContainText("1 left out for a red base");
    await expect(page.getByText(/ticket is left out of the comparison of later fixes/)).toContainText("1 ticket is left out");
    await expect(page.getByText(/could not be read is counted and shown as unknown/)).toBeVisible();

    await checkNoSideScroll(page);
    await checkTheme(page, theme.shows);
    await checkAccessible(page);
    expect(shown.answers.unanswered).toEqual([]);
  });

  test("a grouping and a size are chosen from the keyboard and each keeps the other", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open("/outcomes", "Tickets first run in the last 28 days");

    const change = page.getByRole("navigation", { name: "Change size" }).getByRole("link", { name: "small" });
    await change.focus();
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(/change=small/);
    await expect(page.getByText(/of change size small/)).toBeVisible();
    await expect(change).toHaveAttribute("aria-current", "page");

    const model = page.getByRole("navigation", { name: "Compare by" }).getByRole("link", { name: "Model" });
    await model.focus();
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(/group=model/);
    await expect(page).toHaveURL(/change=small/);
    await expect(page.getByRole("table", { name: "Outcomes by model" })).toBeVisible();

    await checkNoSideScroll(page);
    await checkAccessible(page);
    expect(shown.answers.unanswered).toEqual([]);
  });
});
