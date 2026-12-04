import { expect, test } from "@playwright/test";
import { tabTo } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";

const ticket = "/tickets/erinversfeldcodes/gazebolang/12";

for (const size of sizes) {
  test.describe(`the findings panel at ${size.name}px`, () => {
    test.use({ viewport: { width: size.width, height: size.height } });

    test("shows what each finding is, what became of it and who marked it wrong", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open(ticket, "Findings");

      const panel = page.getByRole("region", { name: "Findings" });
      const fixed = panel.getByRole("listitem").filter({ hasText: "An unchecked unwrap in the guard parser" });
      await expect(fixed).toContainText("rust, round 1, before the push, src/guards.rs:41");
      await expect(fixed).toContainText("Severity P1");
      await expect(fixed).toContainText("Asked to change: Parse the pattern first.");
      await expect(fixed).toContainText("Fixed, by the next reading.");
      const rejected = panel.getByRole("listitem").filter({ hasText: "A guard that names no binding" });
      await expect(rejected).toContainText("spec, round 2, review");
      await expect(rejected).toContainText("Rejected, by the next review.");
      await expect(rejected).not.toContainText("Raised again");
      await expect(rejected).toContainText("Marked wrong by maint");
      await expect(rejected.getByRole("button")).toHaveText(/^Take back/);
      expect(shown.answers.unanswered).toEqual([]);
    });

    test("a finding is marked wrong and taken back from the keyboard, and focus stays in the panel", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open(ticket, "Findings");
      const panel = page.getByRole("region", { name: "Findings" });
      const title = "An unchecked unwrap in the guard parser";

      await tabTo(page, `Mark wrong: ${title}`);
      await page.keyboard.press("Enter");

      await expect(panel.getByText("Marked wrong.", { exact: true })).toBeVisible();
      const taken = panel.getByRole("button", { name: `Take back: ${title}` });
      await expect(taken).toBeFocused();
      expect(await page.evaluate(() => document.activeElement?.closest('section[aria-labelledby="findings-heading"]') !== null)).toBe(true);

      await page.keyboard.press("Enter");

      await expect(panel.getByText("Taken back.", { exact: true })).toBeVisible();
      await expect(panel.getByRole("button", { name: `Mark wrong: ${title}` })).toBeFocused();
      expect(shown.answers.unanswered).toEqual([]);
    });

    test("a refused mark is said in the control plane's words, and the control keeps focus", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open(ticket, "Findings");
      const panel = page.getByRole("region", { name: "Findings" });
      const name = "Mark wrong: A finding the control plane no longer has";

      await tabTo(page, name);
      await page.keyboard.press("Enter");

      await expect(panel.getByText("The mark was not made: that finding is not on any run of this ticket")).toBeVisible();
      await expect(panel.getByRole("button", { name })).toBeFocused();
    });
  });
}
