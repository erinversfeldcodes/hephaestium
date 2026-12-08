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

  test("as the name of a group of outcomes stays whole in its cell and is scrolled to inside the table's own box, which the keyboard reaches", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open("/outcomes", "Tickets first run in the last 28 days");

    const cell = page.locator(".table-scroll tbody tr").first().locator("td, th").first();
    await cell.evaluate((el, text) => void (el.textContent = text), long);
    // A table keeps its words whole, so the word is one line in its cell and the box around the table is what scrolls.
    const held = await cell.evaluate((el) => {
      const scroller = el.closest(".table-scroll") as HTMLElement;
      const cell = el.getBoundingClientRect();
      const box = scroller.getBoundingClientRect();
      return { scrolls: scroller.scrollWidth > scroller.clientWidth + 1, tabIndex: scroller.tabIndex, startsInside: cell.left >= box.left - 1, overflow: getComputedStyle(scroller).overflowX };
    });
    expect(held).toEqual({ scrolls: true, tabIndex: 0, startsInside: true, overflow: "auto" });
    // The scrolling box takes focus, so that a person who has only the keyboard can read the rest of the word.
    await page.locator(".table-scroll").first().focus();
    await expect(page.locator(".table-scroll").first()).toBeFocused();
    await checkNoSideScroll(page);
    expect(shown.answers.unanswered).toEqual([]);
  });

  test("as the words of the why panel is held inside the panel", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open("/tickets/erinversfeldcodes/gazebolang/12", "Why");

    await page.locator(".why-said").evaluate((el, text) => void (el.textContent = text), long);
    await page.locator(".why-cites li").first().evaluate((el, text) => void (el.textContent = text), long);
    await checkContained(page, "section[aria-labelledby=why-heading]");
    await checkNoSideScroll(page);
    expect(shown.answers.unanswered).toEqual([]);
  });
});
