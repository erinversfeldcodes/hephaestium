import { expect, test } from "@playwright/test";
import { checkAccessible, checkKeyboard, checkNoSideScroll, checkTheme } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";

// A ticket whose latest verdict has a requirement that is not met, and one earlier verdict: the
// panel's loud row and its folded verdicts, opened from the keyboard, in each theme and width.
const judged = "/tickets/erinversfeldcodes/gazebolang/19";

for (const theme of themes) {
  for (const size of sizes) {
    test.describe(`the verdict, ${theme.name}, ${size.name}px`, () => {
      test.use({ viewport: { width: size.width, height: size.height } });

      test("shows the requirement not met opened, folds the earlier verdicts, and is readable", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(judged, "Teach the parser about guards");

        const panel = page.getByRole("region", { name: "Verdict" });
        await expect(panel).toContainText("3 of 4 requirements met");
        const unmet = panel.locator("#req-2");
        await expect(unmet).toContainText("The error names the function but not the line.");
        await expect(unmet.locator(".ev")).not.toContainText("not met");
        await expect(panel.locator("#req-3")).toContainText("newly met");
        // The row that is not met is told from the others by more than its colour: a cross, the words, and its detail.
        await expect(unmet.getByRole("img", { name: "not met" })).toHaveText("✕");

        // What is owed is under the rows: when, the command, what settles it, and who does what.
        const owed = panel.getByRole("list", { name: "What is owed" });
        await expect(owed).toContainText("A day of soak with no errors");
        await expect(owed).toContainText("Start the soak on the staging deploy, by the maintainer");
        await expect(owed).toContainText("Arrives of itself");

        await checkKeyboard(page);

        const folded = panel.getByText("Earlier verdicts (1)");
        await folded.focus();
        await page.keyboard.press("Enter");
        const past = panel.locator("details.past > summary");
        await expect(past).toBeVisible();
        await past.focus();
        await page.keyboard.press("Space");
        await expect(panel.getByText("Since then: requirement 3 went from not met to met. Requirement 2 is still not met.")).toBeVisible();
        await expect(panel.getByText("met in the latest")).toBeVisible();

        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);
        expect(shown.answers.unanswered).toEqual([]);
      });
    });
  }
}
