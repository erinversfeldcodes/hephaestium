import { expect, test } from "@playwright/test";
import { checkAccessible, checkNoSideScroll, checkTheme } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";
import { failedRun, failedRunDetail } from "./wire";

// A run's page says the gate the run stopped at and links the branch it pushed, and says neither
// of a run that stopped at no gate and pushed no branch.
for (const theme of themes) {
  for (const size of sizes) {
    test.describe(`a run's gate and branch, ${theme.name}, ${size.name}px`, () => {
      test.use({ viewport: { width: size.width, height: size.height } });

      test("a failed run says the gate and links its own branch, reachable by keyboard", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(`/runs/${failedRun}`, "Failed at the gate");

        await expect(page.getByText(`Failed at the gate ${failedRunDetail.failedGate}.`)).toBeVisible();
        const link = page.getByRole("link", { name: /Open the branch/ });
        await expect(link).toHaveAttribute("href", failedRunDetail.branch!.url!);
        await link.focus();
        await expect(link).toBeFocused();
        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("a run says how large its context grew, and one with no record says it is not recorded", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(`/runs/${failedRun}`, "Failed at the gate");

        const panel = page.getByRole("region", { name: "Context" });
        await expect(panel.getByText("148k")).toBeVisible();
        await expect(panel.getByText("90%")).toBeVisible();
        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);

        await shown.open("/runs/w-2", "Review");
        await expect(page.getByRole("region", { name: "Context" }).getByText(/not recorded/)).toBeVisible();
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("a run says what was refused it, and one with none says so", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(`/runs/${failedRun}`, "Failed at the gate");

        const panel = page.getByRole("region", { name: "Refused" });
        await expect(panel.getByText("1 action refused")).toBeVisible();
        await expect(panel.getByText("Bash: pkill -f cargo")).toBeVisible();
        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);

        await shown.open("/runs/w-2", "Review");
        await expect(page.getByRole("region", { name: "Refused" }).getByText(/Nothing was refused/)).toBeVisible();
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("a run that stopped at no gate and pushed no branch says neither", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open("/runs/w-2", "Review");

        await expect(page.getByText(/Failed at the gate/)).toHaveCount(0);
        await expect(page.getByRole("link", { name: /Open the branch/ })).toHaveCount(0);
        expect(shown.answers.unanswered).toEqual([]);
      });
    });
  }
}
