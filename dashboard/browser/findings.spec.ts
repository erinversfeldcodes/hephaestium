import { expect, test } from "@playwright/test";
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
  });
}
