import { expect, test } from "@playwright/test";
import { checkContained, tabTo } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";

for (const size of sizes) {
  test.describe(`the fleet page at ${size.name}px`, () => {
    test.use({ viewport: { width: size.width, height: size.height } });

    test("the slots to predict for are typed and asked for from the keyboard alone, and the answer is for them", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open("/fleet", "Where it binds");
      await expect(page.getByText(/for 2 slots and at most 3 open tickets/)).toBeVisible();

      await tabTo(page, "");
      await page.keyboard.press("ControlOrMeta+A");
      await page.keyboard.type("3");
      await page.keyboard.press("Enter");

      await expect(page.getByText(/for 3 slots and at most 5 open tickets/)).toBeVisible();
      await expect(page).toHaveURL(/\/fleet\?slots=3$/);
      expect(shown.answers.unanswered).toEqual([]);
    });

    test("where too few runs were recorded it says so and predicts nothing, whichever way it is asked", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open("/fleet?slots=5", "Nothing is predicted");

      await expect(page.getByRole("status")).toContainText("7 runs ended in the 14 days read, and at least 20 are needed");
      await expect(page.getByText("Where it binds")).toHaveCount(0);
      expect(shown.answers.unanswered).toEqual([]);
    });

    test("the prediction, where it binds and the back-test are on screen, each with its figures", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open("/fleet", "Where it binds");

      await expect(page.getByText("Now: demand. Next, once that is relaxed: open-ticket limit.")).toBeVisible();
      await expect(page.getByRole("row", { name: /Runs a day/ })).toContainText("+2.5%");
      await expect(page.getByText("Mean error over 2 figures: 2.5%, ignoring its sign.")).toBeVisible();
    });
  });
}

for (const theme of themes) {
  test.describe(`the fleet page in the ${theme.name} theme`, () => {
    test("the binding constraint is marked by more than colour, and the page holds its content", async ({ page }) => {
      const shown = await prepare(page, origin, theme);
      await shown.open("/fleet", "Where it binds");

      const binding = page.locator('li[data-binds="true"]');
      await expect(binding).toContainText("demand");
      await expect(page.getByText("Now: demand.")).toBeVisible();
      expect(shown.answers.unanswered).toEqual([]);
    });
  });
}

test.describe("the fleet page on a narrow screen", () => {
  test.use({ viewport: { width: 390, height: 844 } });

  test("the constraints and the back-test hold their words inside the screen", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/fleet", "Where it binds");

    await checkContained(page, ".constraints");
    const widest = await page.evaluate(() => document.documentElement.scrollWidth);
    expect(widest).toBeLessThanOrEqual(390);
  });
});
