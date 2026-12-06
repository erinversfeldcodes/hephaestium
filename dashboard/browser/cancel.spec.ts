import { expect, test } from "@playwright/test";
import { checkAccessible, checkNoSideScroll, checkTheme } from "./checks";
import { endedRun, queuedRun } from "./wire";
import { origin, prepare, sizes, themes } from "./pages";

// Cancelling a run asks first, in the page, and is done from the keyboard: the focus goes to the
// safe choice, comes back to the control when the person declines, and goes to the answer.
for (const theme of themes) {
  for (const size of sizes) {
    test.describe(`cancelling a run, ${theme.name}, ${size.name}px`, () => {
      test.use({ viewport: { width: size.width, height: size.height } });

      test("asks first, keeps focus where the person is, and says what the control plane answered", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open("/runs/w-2", "Review");

        const cancel = page.getByRole("button", { name: "Cancel review run" });
        await cancel.focus();
        await page.keyboard.press("Enter");
        const confirm = page.getByRole("group", { name: "Confirm cancelling review run" });
        await expect(confirm).toBeVisible();
        await expect(confirm.getByRole("button", { name: "No, keep it" })).toBeFocused();
        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);

        await page.keyboard.press("Enter");
        await expect(confirm).toBeHidden();
        await expect(cancel).toBeFocused();

        await page.keyboard.press("Enter");
        await page.keyboard.press("Shift+Tab");
        await expect(confirm.getByRole("button", { name: "Yes, cancel it" })).toBeFocused();
        await page.keyboard.press("Space");
        const answer = page.getByRole("status").filter({ hasText: "Asked to stop" });
        await expect(answer).toBeVisible();
        await expect(answer).toBeFocused();
        await checkAccessible(page);
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("says what the control plane answered when the run had ended, and leaves the run as served", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(`/runs/${endedRun}`, "Review");
        const posts: string[] = [];
        page.on("request", (request) => {
          if (request.method() === "POST") posts.push(new URL(request.url()).pathname);
        });
        const state = page.locator(".state");
        await expect(state).toHaveAttribute("data-state", "running");

        const cancel = page.getByRole("button", { name: "Cancel review run" });
        await cancel.focus();
        await page.keyboard.press("Enter");
        const confirm = page.getByRole("group", { name: "Confirm cancelling review run" });
        await expect(confirm.getByRole("button", { name: "No, keep it" })).toBeFocused();
        // Nothing is sent until the person says yes.
        expect(posts).toEqual([]);

        await page.keyboard.press("Shift+Tab");
        await expect(confirm.getByRole("button", { name: "Yes, cancel it" })).toBeFocused();
        await page.keyboard.press("Enter");
        const refusal = page.getByRole("alert").filter({ hasText: "Not cancelled: the workload has ended already" });
        await expect(refusal).toBeVisible();
        await expect(refusal).toBeFocused();
        expect(posts).toEqual([`/api/workloads/${endedRun}/cancel`]);
        // No success is shown, and the run is as the control plane served it.
        await expect(page.getByText("Cancelled.")).toHaveCount(0);
        await expect(page.getByText("Asked to stop")).toHaveCount(0);
        await expect(state).toHaveAttribute("data-state", "running");
        await expect(state).toHaveText("running");
        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("says a run no worker had taken ended at once, and shows the run as cancelled", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(`/runs/${queuedRun}`, "Review");
        const state = page.locator(".state");
        await expect(state).toHaveAttribute("data-state", "queued");

        await page.getByRole("button", { name: "Cancel review run" }).click();
        await page.getByRole("button", { name: "Yes, cancel it" }).click();
        const answer = page.getByRole("status").filter({ hasText: "Cancelled." });
        await expect(answer).toBeVisible();
        await expect(answer).toBeFocused();
        // It ended at once, so it is not asked to stop, and the page reads the run as it now is.
        await expect(page.getByText("Asked to stop")).toHaveCount(0);
        await expect(state).toHaveAttribute("data-state", "cancelled");
        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("is among the runs of the ticket page, and does not widen it", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open("/tickets/erinversfeldcodes/gazebolang/12", "Teach the parser about guards");
        const table = page.getByRole("table", { name: "Runs in a table" });
        await table.getByRole("button", { name: /^Cancel/ }).click();
        await expect(table.getByRole("group")).toBeVisible();
        await checkNoSideScroll(page);
        await checkAccessible(page);
      });
    });
  }
}
