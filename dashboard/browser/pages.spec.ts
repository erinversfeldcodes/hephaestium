import { expect, test } from "@playwright/test";
import { checkAccessible, checkActivation, checkKeyboard, checkNoSideScroll, checkTheme, watchClicks } from "./checks";
import { eachThemeAndSize, origin, pages, prepare, themes } from "./pages";

// Every page, in each theme and at each width. The screenshots are kept for a person to look at;
// they are not compared with anything.
for (const route of pages) {
  eachThemeAndSize(route.name, (theme, size) => {
    test("is reached by Tab in order, with a visible focus", async ({ page }) => {
      const shown = await prepare(page, origin, theme);
      await shown.open(route.path, route.ready);
      await checkKeyboard(page);
      expect(shown.answers.unanswered).toEqual([]);
    });

    // Whether a control answers a key does not depend on its colours, and this test opens the page afresh for
    // each control, so it is the slowest by far (over half the time of the suite): it runs in the first theme
    // at each width, and every other test of the page runs in every theme.
    if (theme === themes[0]) {
      test("each control is used from the keyboard as its kind is", async ({ page }) => {
        // Each control is tried on a page opened afresh, so the cost is the page's controls times
        // its load: the board takes about half the default thirty seconds on a fast machine.
        test.setTimeout(120_000);
        const shown = await prepare(page, origin, theme);
        const clicks = await watchClicks(page);
        await checkActivation(page, clicks, () => shown.open(route.path, route.ready), () => shown.answers.quiet());
      });
    }

    test("does not scroll sideways, shows the theme, and has no serious accessibility violation", async ({ page }) => {
      const shown = await prepare(page, origin, theme);
      await shown.open(route.path, route.ready);
      await page.screenshot({ path: `browser-screenshots/${route.name}-${theme.name}-${size.name}.png`, fullPage: true });
      await checkTheme(page, theme.shows);
      await checkNoSideScroll(page);
      await checkAccessible(page);
    });
  });
}
