import { expect, test } from "@playwright/test";
import { checkContained, checkNoSideScroll } from "./checks";
import { eachThemeAndSize, origin, prepare } from "./pages";

// A word with no place to break, longer than the screen, as a requirement, a skill or a model name
// can be: it is held in the box that shows it, and the page does not scroll sideways.
const long = "x".repeat(240);

eachThemeAndSize("a word longer than the screen", (theme) => {
  test("in a requirement of the verdict is held inside the verdict panel", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open("/tickets/erinversfeldcodes/gazebolang/19", "Teach the parser about guards");

    await page.locator("#verdict .vrow .req").first().evaluate((el, text) => void (el.textContent = text), long);
    await expect(page.locator("#verdict .vrow .req").first()).toHaveText(long);
    await checkContained(page, "#verdict");
    await checkNoSideScroll(page);
    expect(shown.answers.unanswered).toEqual([]);
  });

  test("as the name of a group of outcomes does not widen the page", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open("/outcomes", "Tickets first run in the last 28 days");

    await page.locator(".table-scroll tbody tr").first().locator("td, th").first().evaluate((el, text) => void (el.textContent = text), long);
    await checkNoSideScroll(page);
    expect(shown.answers.unanswered).toEqual([]);
  });
});
