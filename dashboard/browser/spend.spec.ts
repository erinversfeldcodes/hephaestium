import { expect, test } from "@playwright/test";
import { checkAccessible, checkNoSideScroll, checkTheme } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";

// The chart of the spend page: each column names its day and amount when focused or pointed at,
// its label stays inside the screen at either end, and the page is readable in each theme and
// width. The page's own controls are walked in pages.spec.ts.
for (const theme of themes) {
  for (const size of sizes) {
    test.describe(`the spend page, ${theme.name}, ${size.name}px`, () => {
      test.use({ viewport: { width: size.width, height: size.height } });

      test("names a column's day and amount on focus and on hover, inside the screen, and is readable", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open("/spend", "All repositories, last 14 days.");

        const columns = page.getByRole("list", { name: "Spend per day, last 14 days" }).getByRole("listitem");
        await expect(columns).toHaveCount(14);
        await expect(columns.last()).toHaveAccessibleName(/^Today, .*: \$21\.40$/);
        // The reviews' share and the runs that ended today come from the overview, as the page's other figures do.
        const tiles = page.locator(".tiles");
        await expect(tiles).toContainText("Reviews");
        await expect(tiles).toContainText("20%");
        await expect(tiles).toContainText("Runs finished today3UTC date");
        // A day with no spend is still a column, of the least height.
        const heights = await columns.evaluateAll((nodes) => nodes.map((n) => n.getBoundingClientRect().height));
        expect(Math.min(...heights)).toBeGreaterThan(0);
        expect(Math.min(...heights)).toBeLessThan(3);

        for (const index of [0, 6, 13]) {
          const column = columns.nth(index);
          await column.focus();
          const tip = column.locator(".tip");
          await expect(tip).toBeVisible();
          const box = (await tip.boundingBox())!;
          expect(box.x).toBeGreaterThanOrEqual(0);
          expect(box.x + box.width).toBeLessThanOrEqual(size.width);
          await checkAccessible(page);
        }
        await columns.nth(5).hover();
        await expect(columns.nth(5).locator(".tip")).toBeVisible();

        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("keeps the view of one repository, and links back", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open("/spend?repository=erinversfeldcodes%2Fgazebolang", "the last 14 days");
        await expect(page.getByRole("link", { name: "All repositories" })).toBeVisible();
        await expect(page.getByRole("table")).toBeVisible();
        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);
      });
    });
  }
}
