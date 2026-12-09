import { expect, test } from "@playwright/test";
import { checkAccessible, checkActivation, checkContained, checkKeyboard, checkNoSideScroll, checkTheme, watchClicks } from "./checks";
import { origin, prepare, themes } from "./pages";

// A check that has never failed is not known to work. Each is shown a page with one fault put in,
// and must refuse it, for the reason it exists.
test.describe("a planted fault is refused", () => {
  test.use({ viewport: { width: 390, height: 844 } });

  test("a page with no focus indicator", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/board", "Board");
    await checkKeyboard(page);
    await page.addStyleTag({ content: "*:focus, *:focus-visible { outline: none !important; }" });
    await expect(checkKeyboard(page)).rejects.toThrow(/no visible focus indicator/);
  });

  test("a control that Tab does not reach", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/board", "Board");
    await page.evaluate(() => document.querySelector("main a[href]")?.setAttribute("tabindex", "-1"));
    await expect(checkKeyboard(page)).rejects.toThrow(/did not reach the controls/);
  });

  test("an element wider than the window", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/board", "Board");
    await checkNoSideScroll(page);
    await page.evaluate(() => {
      const box = document.createElement("div");
      box.style.width = "600px";
      box.textContent = "fixed";
      document.querySelector("main")?.append(box);
    });
    await expect(checkNoSideScroll(page)).rejects.toThrow(/wider than the window/);
  });

  test("a queued row whose content spills out of it", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/queue", "Queue");
    await checkContained(page, ".row.queued");
    await page.evaluate(() => {
      const wide = document.createElement("span");
      wide.style.cssText = "display:inline-block;width:900px";
      wide.textContent = "fixed";
      document.querySelector(".row.queued .title")?.append(wide);
    });
    await expect(checkContained(page, ".row.queued")).rejects.toThrow(/does not hold its content/);
  });

  test("text whose colour fails contrast in the dark theme", async ({ page }) => {
    const shown = await prepare(page, origin, themes[1]);
    await shown.open("/workers", "Workers");
    await checkAccessible(page);
    await page.addStyleTag({ content: "main h2, main label { color: #555 !important; }" });
    await expect(checkAccessible(page)).rejects.toThrow(/color-contrast/);
  });

  test("a link that does nothing when Enter is pressed on it", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    const clicks = await watchClicks(page);
    await page.addInitScript(() => {
      // Enter is taken before the page can turn it into a click, as a control built from a plain element would.
      document.addEventListener(
        "keydown",
        (event) => {
          if (event.key === "Enter" && (event.target as HTMLElement).tagName === "A") event.preventDefault();
        },
        true,
      );
    });
    await expect(checkActivation(page, clicks, () => shown.open("/queue", "Queue"), () => shown.answers.quiet())).rejects.toThrow(/was not activated by Enter/);
  });

  test("a page that offers other controls each time it is opened", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    const clicks = await watchClicks(page);
    let opened = 0;
    await expect(
      checkActivation(
        page,
        clicks,
        async () => {
          await shown.open("/queue", "Queue");
          opened += 1;
          // From the second opening a control is added, and stays: the page never settles on the first's.
          if (opened > 1) await page.evaluate(() => document.querySelector("main")?.insertAdjacentHTML("afterbegin", "<button>extra</button>"));
        },
        () => shown.answers.quiet(),
      ),
    ).rejects.toThrow(/offered other controls/);
  });

  test("a page that shows the dark theme when the light one is asked for", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/board", "Board");
    await checkTheme(page, "light");
    await page.addStyleTag({ content: "body { background: #101010 !important; color: #f0f0f0 !important; }" });
    await expect(checkTheme(page, "light")).rejects.toThrow(/theme was asked for/);
  });

  test("text that is the colour of its ground in the theme on show", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/board", "Board");
    await page.addStyleTag({ content: "body { color: #f4f4f4 !important; }" });
    await expect(checkTheme(page, "light")).rejects.toThrow(/nearly the colour of its ground/);
  });
});
