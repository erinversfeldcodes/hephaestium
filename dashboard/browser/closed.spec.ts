import { test } from "@playwright/test";
import { checkAccessible, checkNoSideScroll, checkTheme } from "./checks";
import { origin, prepare, themes } from "./pages";

// A ticket whose pull request was closed without merging reads differently from one with an open
// pull request (the checks are not shown, and the track says why it stopped), and is the one place
// those colours are used. It is the ticket page, which every size and the keyboard are already
// checked on, so what is checked here is what is particular to it: the colours in each theme.
for (const theme of themes) {
  test(`a closed pull request, ${theme.name}: shows the theme, does not scroll sideways and is readable`, async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open("/tickets/erinversfeldcodes/gazebolang/16", "A ticket whose pull request was closed");
    await checkTheme(page, theme.shows);
    await checkNoSideScroll(page);
    await checkAccessible(page);
  });
}
