import { expect, test } from "@playwright/test";
import { checkAccessible, checkNoSideScroll, checkTheme } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";

// A ticket whose first run ran under an older release: the line that says so, the row that is
// marked, and the table that scrolls inside its own box, in each theme and width.
const revised = "/tickets/erinversfeldcodes/gazebolang/18";

for (const theme of themes) {
  for (const size of sizes) {
    test.describe(`what ran a ticket, ${theme.name}, ${size.name}px`, () => {
      test.use({ viewport: { width: size.width, height: size.height } });

      test("says the release moved, marks the row, and holds its table in its own box", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open(revised, "A ticket that was revised twice");

        const panel = page.getByRole("region", { name: "What ran it" });
        await expect(panel).toContainText("The Athenaeum release changed while the ticket was running: v0.26.0, then v0.26.1.");
        await expect(panel.getByRole("row", { name: /^Implementation/ })).toContainText("v0.26.0 differs");
        await expect(panel.getByRole("row", { name: /^Revision 1/ })).not.toContainText("differs");

        // The release links to its page, each step names its worker, and a skill is a chip with its hash and use that links to its text.
        await expect(panel.locator(".vers").getByRole("link", { name: /v0\.26\.1/ })).toHaveAttribute("href", /\/releases\/tag\/v0\.26\.1$/);
        await expect(panel.locator(".vers")).toContainText("worker: mac-studio");
        await expect(panel.locator(".vers")).toContainText("build time: not recorded");
        await expect(panel.getByRole("row", { name: /^Implementation/ })).toContainText("mac-studio");
        const chip = panel.getByRole("row", { name: /^Revision 1/ }).getByRole("link", { name: /^baseline/ });
        await expect(chip).toHaveAttribute("href", /\/blob\/v0\.26\.1\/skills\/baseline\/SKILL\.md$/);
        await expect(chip).toContainText("loaded");

        // The table scrolls inside its own box, which the keyboard can reach.
        const box = panel.locator(".table-scroll");
        await box.focus();
        await expect(box).toBeFocused();
        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);
        expect(shown.answers.unanswered).toEqual([]);
      });
    });
  }
}
