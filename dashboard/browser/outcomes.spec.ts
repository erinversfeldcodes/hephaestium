import { expect, test } from "@playwright/test";
import { checkAccessible, checkNoSideScroll, checkTheme } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";

// The outcomes page: each measure is shown with what is known and what is not, a grouping and a
// size are chosen from the keyboard and keep each other, and the wide table is held in its own
// box at every width and readable in each theme. Every control is also walked in pages.spec.ts.
for (const theme of themes) {
  for (const size of sizes) {
    test.describe(`the outcomes page, ${theme.name}, ${size.name}px`, () => {
      test.use({ viewport: { width: size.width, height: size.height } });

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
  }
}
