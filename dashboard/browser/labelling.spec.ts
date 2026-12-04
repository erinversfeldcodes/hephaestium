import { expect, test } from "@playwright/test";
import { checkAccessible, checkNoSideScroll, checkTheme, tabTo } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";

// Labelling is done from the keyboard alone, one thing at a time, and the calibration table is
// readable in each theme and width without the page scrolling sideways.
for (const theme of themes) {
  for (const size of sizes) {
    test.describe(`the labelling page, ${theme.name}, ${size.name}px`, () => {
      test.use({ viewport: { width: size.width, height: size.height } });

      test("a thing is labelled from the keyboard, the next is offered, and focus moves to its first decision", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open("/labelling", "Is this finding right?");
        const region = page.getByRole("region", { name: "Labelling" });

        await expect(region).toContainText("0 labelled, 2 left to label.");
        await tabTo(page, "Right, it is a problem");
        await page.keyboard.press("Enter");

        await expect(region.getByRole("heading", { name: "Is this requirement met?" })).toBeVisible();
        await expect(region).toContainText("1 labelled, 1 left to label.");
        await expect(region.getByRole("button", { name: "Not met" })).toBeFocused();

        // The second decision of the next thing is reached by one Tab and used with the space bar.
        await page.keyboard.press("Tab");
        await expect(region.getByRole("button", { name: "Met", exact: true })).toBeFocused();
        await page.keyboard.press("Space");

        await expect(region.getByRole("heading", { name: "Nothing left to label" })).toBeVisible();
        await expect(region.getByRole("heading", { name: "Nothing left to label" })).toBeFocused();
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("shows each judge's figures with the sample, flags the one below its threshold, and is readable", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open("/labelling", "Is this finding right?");

        const table = page.getByRole("table");
        const rust = table.getByRole("row", { name: /^rust 25 64%/ });
        await expect(rust).toContainText("Below 80%");
        await expect(table.getByRole("row", { name: /^completeness 3 100%/ })).toContainText("Needs 17 more labels");

        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);
        expect(shown.answers.unanswered).toEqual([]);
      });
    });
  }
}
