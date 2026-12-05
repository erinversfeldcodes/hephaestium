import { expect, test } from "@playwright/test";
import { checkContained, tabTo } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";

const ticket = "/tickets/erinversfeldcodes/gazebolang/12";

for (const size of sizes) {
  test.describe(`the why panel at ${size.name}px`, () => {
    test.use({ viewport: { width: size.width, height: size.height } });

    test("says where the ticket stands and what started each run", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open(ticket, "Why");

      const panel = page.getByRole("region", { name: "Why" });
      await expect(panel).toContainText("Nothing went wrong");
      await expect(panel.getByRole("list", { name: "What started each run" })).toContainText("approved by octocat");
      await expect(panel.getByRole("list", { name: "The spans it rests on" })).toContainText("s-w2");
      expect(shown.answers.unanswered).toEqual([]);
    });

    test("two attempts are chosen and compared from the keyboard, and what differed is read in the panel", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open(ticket, "Why");
      const panel = page.getByRole("region", { name: "Why" });

      // A select's text is its options, so it is reached by Tab until the one labelled so has focus.
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      for (let press = 0; press < 60 && !(await panel.getByLabel("First attempt").evaluate((el) => el === document.activeElement)); press += 1) {
        await page.keyboard.press("Tab");
      }
      await expect(panel.getByLabel("First attempt")).toBeFocused();
      // The first is chosen as the review and the second as the implementation, the other way round from how they began.
      // By typing the first letter of the option, which every browser answers the same on a closed select.
      await page.keyboard.type("r");
      await page.keyboard.press("Tab");
      await expect(panel.getByLabel("Second attempt")).toBeFocused();
      await page.keyboard.type("i");
      await tabTo(page, "Compare");
      await page.keyboard.press("Enter");

      const differed = panel.getByRole("list", { name: "What differed" });
      await expect(differed).toContainText("First (review)");
      await expect(differed).toContainText("Second (implementation)");
      await expect(differed).toContainText("How it ended");
      await expect(differed).toContainText("completed");
      await expect(differed).toContainText("running");
      await expect(panel.getByRole("button", { name: "Compare" })).toBeFocused();
      expect(shown.answers.unanswered).toEqual([]);
    });

    test("what is not in the trace is opened and closed from the keyboard", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open(ticket, "Why");

      const text = page.getByText("webhook deliveries: only an id and the time received are kept");
      await expect(text).toBeHidden();
      await tabTo(page, "What is not in the trace");
      await page.keyboard.press("Enter");
      await expect(text).toBeVisible();
      await page.keyboard.press("Space");
      await expect(text).toBeHidden();
    });
  });
}

for (const theme of themes) {
  test(`the why panel's words keep the contrast the ${theme.name} theme asks for`, async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open(ticket, "Why");
    await page.getByRole("button", { name: "Compare" }).click();
    await expect(page.getByRole("list", { name: "What differed" })).toBeVisible();

    const ratios = await page.evaluate(() => {
      const colour = (css: string) => {
        const [r = 0, g = 0, b = 0] = css.match(/[\d.]+/g)?.map(Number) ?? [];
        const channel = (v: number) => {
          const s = v / 255;
          return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
        };
        return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
      };
      const panel = document.querySelector('section[aria-labelledby="why-heading"]') as HTMLElement;
      const behind = colour(getComputedStyle(panel).backgroundColor);
      return [...panel.querySelectorAll("p, li, dt, dd, summary, strong, code, label, h3, h4")].map((el) => {
        const text = colour(getComputedStyle(el).color);
        return { name: `${el.tagName} ${(el.textContent ?? "").slice(0, 30)}`, ratio: (Math.max(text, behind) + 0.05) / (Math.min(text, behind) + 0.05) };
      });
    });
    expect(ratios.length).toBeGreaterThan(5);
    for (const { name, ratio } of ratios) expect(ratio, name).toBeGreaterThanOrEqual(4.5);
  });
}

test.describe("the why panel on a narrow screen", () => {
  test.use({ viewport: { width: 390, height: 844 } });

  test("the choice of attempts and what differed stay inside the panel", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open(ticket, "Why");
    await page.getByRole("button", { name: "Compare" }).click();
    await expect(page.getByRole("list", { name: "What differed" })).toBeVisible();

    await checkContained(page, 'section[aria-labelledby="why-heading"]');
  });
});
