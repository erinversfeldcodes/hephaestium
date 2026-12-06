import { expect, test } from "@playwright/test";
import { checkAccessible, checkNoSideScroll, checkTheme } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";

// The parts of the design that no ticket of their own asks for: the board as the home page with
// the time on a step that is going, the findings of each lens as bars with their words, and each
// gate's history across runs.
for (const theme of themes) {
  for (const size of sizes) {
    test.describe(`the design's own parts, ${theme.name}, ${size.name}px`, () => {
      test.use({ viewport: { width: size.width, height: size.height } });

      test("the board is the home page, and says how long a ticket in flight has been going", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open("/", "Board");

        await expect(page.getByRole("heading", { name: "Board", level: 2 })).toBeVisible();
        await expect(page.getByRole("link", { name: "Board" })).toHaveAttribute("aria-current", "page");
        await expect(page.getByRole("link", { name: "Tickets" })).toHaveCount(0);
        const stage = page.locator(".row", { hasText: "Teach the parser about guards" }).first().locator(".stage");
        await expect(stage).toContainText(/Implementing · 1 h (34|35|36) m elapsed/);
        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("findings by lens are bars with their words, and each gate's history is across runs", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await shown.open("/tickets/erinversfeldcodes/gazebolang/18", "A ticket that was revised twice");

        const lenses = page.getByRole("region", { name: "Findings by lens" });
        const rows = lenses.getByRole("list", { name: "Findings by lens, fixed and left" }).getByRole("listitem");
        await expect(rows.nth(0)).toContainText("security1 fixed · 0 left");
        await expect(rows.nth(1)).toContainText("specreading now · 0 fixed · 1 left");
        // A lens that read the ticket and found nothing says none, and its bar holds nothing.
        await expect(rows.nth(2)).toContainText("systemnone");
        await expect(rows.nth(2)).not.toContainText("fixed");
        expect(await rows.nth(2).locator(".bar-small b").evaluateAll((bars) => bars.map((b) => Math.round(b.getBoundingClientRect().width)))).toEqual([0, 0]);
        // The bar of what was fixed is as wide as its share, and has a track of the same width as the others.
        const widths = await rows.nth(0).locator(".bar-small b").evaluateAll((bars) => bars.map((b) => Math.round(b.getBoundingClientRect().width)));
        const track = await rows.nth(0).locator(".bar-small").evaluate((bar) => Math.round(bar.getBoundingClientRect().width));
        expect(widths[0]).toBe(track);
        expect(widths[1]).toBe(0);

        const gates = page.getByRole("region", { name: "Gates" });
        await expect(gates.getByRole("list", { name: "Each gate across runs" })).toContainText("failed (Implementation), then passed (Revision 1), then passed (Revision 2)");
        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);
        expect(shown.answers.unanswered).toEqual([]);
      });
    });
  }
}
