import { expect, test } from "@playwright/test";
import { checkAccessible, checkKeyboard, checkNoSideScroll, checkTheme } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";

// A ticket with a revision for a failed gate, a round of review, a revision for what blocked and a
// round still being read: the longest story the page tells. The ticket page's own controls are
// walked in pages.spec.ts on a short one; what is checked here is the steps, opened and closed.
const revised = "/tickets/erinversfeldcodes/gazebolang/18";

for (const theme of themes) {
  for (const size of sizes) {
    test.describe(`how it went, ${theme.name}, ${size.name}px`, () => {
      test.use({ viewport: { width: size.width, height: size.height } });

      test("a step opens and closes from the keyboard and keeps focus, and the panel is readable", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(revised, "A ticket that was revised twice");

        // Tab is walked from the top of the page, with the steps that are going on open.
        await checkKeyboard(page);

        const panel = page.getByRole("region", { name: "How it went" });
        const round = panel.getByRole("button", { name: /^Review, round 1/ });
        await expect(round).toHaveAttribute("aria-expanded", "false");
        await round.focus();
        await page.keyboard.press("Enter");
        await expect(round).toHaveAttribute("aria-expanded", "true");
        await expect(round).toBeFocused();
        await expect(panel.getByText("Two tests reuse the same workload id")).toBeVisible();
        await expect(panel.getByText("Fixed in revision 2")).toBeVisible();
        await expect(panel.getByText("Still open")).toBeVisible();

        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);

        await round.focus();
        await page.keyboard.press("Space");
        await expect(round).toHaveAttribute("aria-expanded", "false");
        await expect(round).toBeFocused();
        await expect(panel.getByText("Two tests reuse the same workload id")).toBeHidden();
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("the gate a run failed at is a step of its own, from the run, and opens to what the gate printed", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(revised, "A ticket that was revised twice");

        const gate = page.getByRole("region", { name: "How it went" }).getByRole("button", { name: /^Gate failed: format-rust/ });
        await gate.focus();
        await page.keyboard.press("Enter");
        await expect(gate).toHaveAttribute("aria-expanded", "true");
        await expect(page.getByLabel("Output of format-rust").first()).toContainText("cargo fmt --check exited with code 1");
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("an opened run says what it did in a sentence, in its own step only, and a run still going says none", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(revised, "A ticket that was revised twice");

        const panel = page.getByRole("region", { name: "How it went" });
        await panel.getByRole("button", { name: /^Implemented/ }).click();
        await expect(page.locator("#step-r-a .did")).toHaveText("What it did: Finished.");
        // The review still being read is open, being going, and has no sentence to give.
        await expect(page.locator("#step-r-g .did")).toHaveCount(0);
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("the Show label of a step is plain text, not a boxed segment", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(revised, "A ticket that was revised twice");

        const label = page.getByRole("region", { name: "How it went" }).getByRole("button", { name: /^Review, round 1/ }).getByText(/^(Show|Hide)$/);
        const look = await label.evaluate((el) => {
          const style = getComputedStyle(el);
          return { border: style.borderTopWidth, overflow: style.overflow };
        });
        expect(look).toEqual({ border: "0px", overflow: "visible" });
      });

      test("a bar's label in the Runs panel opens the step it names", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(revised, "A ticket that was revised twice");

        await page.locator(".lane .lbl a", { hasText: "Implementation" }).focus();
        await page.keyboard.press("Enter");
        await expect(page.getByRole("button", { name: /^Implemented/ })).toHaveAttribute("aria-expanded", "true");
        await expect(page.locator("#step-r-a")).toBeInViewport();
      });
    });
  }
}
