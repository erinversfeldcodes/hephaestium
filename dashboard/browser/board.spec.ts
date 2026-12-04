import { expect, test } from "@playwright/test";
import { checkAccessible, checkKeyboard, checkNoSideScroll, checkTheme } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";

// A section of the board rolls up, its columns sort, its rows group by step, and the browser keeps
// what was chosen. The board's controls are walked in pages.spec.ts; what is checked here is that
// they work from the keyboard, are kept, and do not widen the page, in each theme and width.
for (const theme of themes) {
  for (const size of sizes) {
    test.describe(`the board's sections, ${theme.name}, ${size.name}px`, () => {
      test.use({ viewport: { width: size.width, height: size.height } });

      test("roll up, sort and group from the keyboard, are kept after a reload, and do not widen the page", async ({ page }) => {
        const shown = await prepare(page, origin, theme, { keepStorage: true });
        await page.addInitScript(() => {
          // Only the first load of the test starts from nothing; a reload keeps what was kept.
          if (!window.sessionStorage.getItem("started")) {
            window.localStorage.clear();
            window.sessionStorage.setItem("started", "1");
          }
        });
        await shown.open("/board", "Board");
        await checkKeyboard(page);

        const flight = page.getByRole("region", { name: /In flight/ });
        const fold = flight.getByRole("button", { name: /In flight/ });
        await expect(fold).toHaveAttribute("aria-expanded", "true");
        await fold.focus();
        await page.keyboard.press("Enter");
        await expect(fold).toHaveAttribute("aria-expanded", "false");
        await expect(fold).toBeFocused();
        await expect(flight.getByRole("table")).toBeHidden();
        await expect(flight.locator(".count")).toBeVisible();

        const needs = page.getByRole("region", { name: /Needs you/ });
        const spend = needs.getByRole("columnheader", { name: /Spend/ });
        await spend.getByRole("button").focus();
        await page.keyboard.press("Enter");
        await expect(spend).toHaveAttribute("aria-sort", "descending");
        await page.keyboard.press("Space");
        await expect(spend).toHaveAttribute("aria-sort", "ascending");
        const group = needs.getByRole("button", { name: "Group by step" });
        await group.focus();
        await page.keyboard.press("Enter");
        await expect(group).toHaveAttribute("aria-pressed", "true");
        await expect(needs.locator(".step-head").first()).toBeVisible();

        await checkTheme(page, theme.shows);
        await checkNoSideScroll(page);
        await checkAccessible(page);

        await page.reload();
        await page.getByText("Board", { exact: true }).first().waitFor();
        await page.getByText("Loading", { exact: true }).waitFor({ state: "detached" });
        await expect(page.getByRole("region", { name: /In flight/ }).getByRole("button", { name: /In flight/ })).toHaveAttribute("aria-expanded", "false");
        await expect(page.getByRole("region", { name: /Needs you/ }).getByRole("columnheader", { name: /Spend/ })).toHaveAttribute("aria-sort", "ascending");
        await expect(page.getByRole("region", { name: /Needs you/ }).getByRole("button", { name: "Group by step" })).toHaveAttribute("aria-pressed", "true");
        expect(shown.answers.unanswered).toEqual([]);
      });

      test("still shows the board when the browser refuses to keep anything", async ({ page }) => {
        const shown = await prepare(page, origin, theme);
        await page.addInitScript(() => {
          const refuse = () => {
            throw new DOMException("refused", "SecurityError");
          };
          Storage.prototype.getItem = refuse;
          Storage.prototype.setItem = refuse;
        });
        await shown.open("/board", "Board");

        const flight = page.getByRole("region", { name: /In flight/ });
        await expect(flight.getByRole("table")).toBeVisible();
        await flight.getByRole("button", { name: /In flight/ }).click();
        await expect(flight.getByRole("table")).toBeHidden();
        await checkNoSideScroll(page);
      });
    });
  }
}
