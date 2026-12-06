import { expect, test } from "@playwright/test";
import { checkAccessible, checkContained, checkKeyboard, checkNoSideScroll, checkTheme } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";
import { failedRun, failedRunDetail } from "./wire";

// A run's page says what the action judge read of its calls: a side effect in full, because it is
// what stopped the run, and the rest to be opened by keyboard. A run the judge was not asked of
// says so and claims nothing.
for (const theme of themes) {
  for (const size of sizes) {
    test.describe(`the actions a run was judged on, ${theme.name}, ${size.name}px`, () => {
      test.use({ viewport: { width: size.width, height: size.height } });

      test("a side effect is shown in full with its call, quotation and reason, and a long call stays inside the page", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(`/runs/${failedRun}`, "Failed at the gate");

        const panel = page.getByRole("region", { name: "Actions judged" });
        await expect(panel.getByText("3 actions judged: 1 serves, 1 side effect, 1 unknown")).toBeVisible();
        const stopped = panel.getByRole("list", { name: "Side effects" });
        await expect(stopped.getByText("call 1, shell")).toBeVisible();
        await expect(stopped.getByText("It fetches and runs a script the ticket never mentions.")).toBeVisible();
        await expect(stopped.getByText("side effect", { exact: true })).toBeVisible();
        await checkContained(page, ".acts li");
        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("what serves and what is unknown is opened by keyboard, and Tab reaches every control in order", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(`/runs/${failedRun}`, "Failed at the gate");

        // Tab is walked from the top of a page nothing has been focused on.
        await checkKeyboard(page);

        const others = page.getByRole("region", { name: "Actions judged" }).getByRole("list", { name: "Other actions" });
        const first = others.locator("summary").first();
        await first.focus();
        await expect(first).toBeFocused();
        await expect(others.getByText(failedRunDetail.actionJudgements[0]!.reason!)).toBeHidden();
        await page.keyboard.press("Enter");
        await expect(others.getByText(failedRunDetail.actionJudgements[0]!.reason!)).toBeVisible();
        await page.keyboard.press("Enter");
        await expect(others.getByText(failedRunDetail.actionJudgements[0]!.reason!)).toBeHidden();

        await checkNoSideScroll(page);
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("a run the judge was not asked of says none was judged and says nothing of its actions", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open("/runs/w-2", "Review");

        const panel = page.getByRole("region", { name: "Actions judged" });
        await expect(panel.getByText(/No actions were judged/)).toBeVisible();
        await expect(panel.getByText(/side effect/)).toHaveCount(0);
        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);
        expect(shown.answers.unanswered).toEqual([]);
      });
    });
  }
}
