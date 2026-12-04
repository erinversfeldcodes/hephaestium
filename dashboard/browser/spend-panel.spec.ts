import { expect, test } from "@playwright/test";
import { checkAccessible, checkNoSideScroll, checkTheme } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";

// The Runs panel read by tokens, and the table behind the spend bars, on the ticket with the most
// runs: the toggle from the keyboard, and the bars and the table in each theme and width.
const revised = "/tickets/erinversfeldcodes/gazebolang/18";

for (const theme of themes) {
  for (const size of sizes) {
    test.describe(`the spend of a ticket, ${theme.name}, ${size.name}px`, () => {
      test.use({ viewport: { width: size.width, height: size.height } });

      test("the toggle is pressed from the keyboard, and the bars and the table are readable", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(revised, "A ticket that was revised twice");

        const runs = page.getByRole("region", { name: "Runs" });
        const tokens = runs.getByRole("button", { name: "Tokens" });
        await expect(runs.getByRole("button", { name: "Time" })).toHaveAttribute("aria-pressed", "true");
        await tokens.focus();
        await page.keyboard.press("Enter");
        await expect(tokens).toHaveAttribute("aria-pressed", "true");
        await expect(tokens).toBeFocused();
        const bars = runs.getByRole("list", { name: "Runs by tokens" });
        await expect(bars.getByRole("listitem").first()).toContainText("1.3M tokens · $0.62");
        await expect(runs.locator(".lanes")).toBeHidden();

        const spend = page.getByRole("region", { name: "Where the spend went" });
        await spend.getByText("Show as a table").focus();
        await page.keyboard.press("Enter");
        await expect(spend.getByRole("table", { name: "Spend by step" })).toBeVisible();

        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);

        await runs.getByRole("button", { name: "Time" }).focus();
        await page.keyboard.press("Space");
        await expect(runs.locator(".lanes")).toBeVisible();
        expect(shown.answers.unanswered).toEqual([]);
      });
    });
  }
}
