import { expect, test } from "@playwright/test";
import { checkContained, tabTo } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";

for (const size of sizes) {
  test.describe(`the health page at ${size.name}px`, () => {
    test.use({ viewport: { width: size.width, height: size.height } });

    test("a ticket an indicator points at is reached by Tab and followed with Enter", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open("/health", "Runs delivering");

      await tabTo(page, "erinversfeldcodes/gazebolang#12");
      await page.keyboard.press("Enter");

      await expect(page).toHaveURL(/\/tickets\/erinversfeldcodes\/gazebolang\/12$/);
    });

    test("the window is chosen from the keyboard with links, keeps the keyboard's place, and says which one is shown", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open("/health", "Runs delivering");

      const choices = page.getByRole("navigation", { name: "Window" });
      await expect(choices.getByRole("link", { name: "28 days" })).toHaveAttribute("aria-current", "page");
      const week = choices.getByRole("link", { name: "7 days" });
      await week.focus();
      await page.keyboard.press("Enter");

      await expect(page).toHaveURL(/\/health\?days=7$/);
      await expect(page.getByText(/the last 7 days/).first()).toBeVisible();
      await expect(week).toHaveAttribute("aria-current", "page");
      await expect(week).toBeFocused();
      await expect(choices.getByRole("link", { name: "28 days" })).not.toHaveAttribute("aria-current", "page");
      for (const days of ["14 days", "90 days"]) await expect(choices.getByRole("link", { name: days })).toBeVisible();
      expect(shown.answers.unanswered).toEqual([]);
    });

    test("the runbook of an alert that is true is reached by Tab and points at its document", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open("/health", "Runs delivering");

      const alert = page.getByRole("list", { name: "Alerts true now" });
      await expect(alert).toContainText("Workers absent");
      await tabTo(page, "Runbook: Workers absent");
      await expect(page.getByRole("link", { name: "Runbook: Workers absent" })).toBeFocused();
      await expect(page.getByRole("link", { name: "Runbook: Workers absent" })).toHaveAttribute(
        "href",
        "https://github.com/erinversfeldcodes/hephaestium/blob/main/docs/runbooks/workers-absent.md",
      );
      expect(shown.answers.unanswered).toEqual([]);
    });

    test("what an indicator cannot know is opened and closed from the keyboard, and is not shown until it is opened", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open("/health", "Control plane availability");

      const text = page.getByText("could not be reached from outside counts as available");
      await expect(text).toBeHidden();
      await tabTo(page, "What control plane availability measures, and what it cannot know");
      await page.keyboard.press("Enter");
      await expect(text).toBeVisible();
      await page.keyboard.press("Space");
      await expect(text).toBeHidden();
      expect(shown.answers.unanswered).toEqual([]);
    });

    test("the window, objective, budget left and sample are each on screen for an indicator", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open("/health", "Runs delivering");

      const indicator = page.getByRole("article", { name: "Worker time wasted" });
      await expect(indicator).toContainText("Budget burnt");
      await expect(indicator).toContainText("No more than 35% of worker time is wasted.");
      await expect(indicator).toContainText("burnt: 2.0 hours of 1.8 hours used");
      await expect(indicator).toContainText("the last 28 days");
      await expect(indicator).toContainText("8 runs");
      expect(shown.answers.unanswered).toEqual([]);
    });
  });
}

for (const theme of themes) {
  test.describe(`the health page in the ${theme.name} theme`, () => {
    test("an alert says which it is in words and its words keep the contrast the theme asks for", async ({ page }) => {
      const shown = await prepare(page, origin, theme);
      await shown.open("/health", "Runs delivering");

      const name = page.locator('.alerts li[data-alert="workers_absent"] strong');
      await expect(name).toHaveText("Workers absent");
      const [text, behind] = await name.evaluate((el) => {
        const colour = (css: string) => {
          const [r = 0, g = 0, b = 0] = css.match(/[\d.]+/g)?.map(Number) ?? [];
          const channel = (v: number) => {
            const s = v / 255;
            return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
          };
          return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
        };
        return [colour(getComputedStyle(el).color), colour(getComputedStyle(el.closest("li") as Element).backgroundColor)];
      });
      expect((Math.max(text!, behind!) + 0.05) / (Math.min(text!, behind!) + 0.05)).toBeGreaterThanOrEqual(4.5);
    });

    test("a burnt budget is told in words and its words keep the contrast the theme asks for", async ({ page }) => {
      const shown = await prepare(page, origin, theme);
      await shown.open("/health", "Runs delivering");

      const verdict = page.getByRole("article", { name: "Runs delivering" }).locator(".verdict");
      await expect(verdict).toHaveText("Budget burnt");
      const [text, behind] = await verdict.evaluate((el) => {
        const colour = (css: string) => {
          const [r = 0, g = 0, b = 0] = css.match(/[\d.]+/g)?.map(Number) ?? [];
          const channel = (v: number) => {
            const s = v / 255;
            return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
          };
          return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
        };
        const surface = getComputedStyle(el.closest("article") as Element).backgroundColor;
        return [colour(getComputedStyle(el).color), colour(surface)];
      });
      const ratio = (Math.max(text!, behind!) + 0.05) / (Math.min(text!, behind!) + 0.05);
      expect(ratio).toBeGreaterThanOrEqual(4.5);
    });
  });
}

test.describe("the health page on a narrow screen", () => {
  test.use({ viewport: { width: 390, height: 844 } });

  test("an alert's words are held inside its box", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/health", "Runs delivering");

    await checkContained(page, '.alerts li[data-alert="workers_absent"]');
  });

  test("an indicator with long words holds them inside its box", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/health", "Runs delivering");

    for (const name of ["Runs delivering", "Worker time wasted", "Control plane availability"]) {
      await checkContained(page, `article[aria-labelledby="health-${{ "Runs delivering": "delivery", "Worker time wasted": "waste", "Control plane availability": "availability" }[name]}"]`);
    }
  });
});
