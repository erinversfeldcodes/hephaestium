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
