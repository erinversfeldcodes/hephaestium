import { expect, test, type Page } from "@playwright/test";
import { checkContained } from "./checks";
import { origin, prepare, sizes, themes } from "./pages";

const long = "A waiting ticket with a very long title that has to wrap on a narrow screen";

const row = (page: Page, title: string) => page.getByRole("listitem").filter({ has: page.getByRole("link", { name: title, exact: true }) });
const order = (page: Page) => page.locator(".row.queued .title > a").allTextContents();

for (const size of sizes) {
  test.describe(`the queue at ${size.name}px`, () => {
    test.use({ viewport: { width: size.width, height: size.height } });

    test("a move made from the keyboard keeps focus on the control that was used, in the same row", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open("/queue", "Queue");
      expect(await order(page)).toEqual([long, "Another", "A run a worker takes first"]);

      await row(page, long).getByRole("button", { name: "Move down" }).focus();
      await page.keyboard.press("Enter");

      await expect(page.getByRole("status")).toHaveText(`Moved ${long}.`);
      await expect.poll(() => order(page)).toEqual(["Another", long, "A run a worker takes first"]);
      await expect(row(page, long).getByRole("button", { name: "Move down" })).toBeFocused();
      expect(shown.answers.unanswered).toEqual([]);
    });

    test("a move that leaves its control with nothing to do hands focus to another control in the same row", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open("/queue", "Queue");

      await row(page, "Another").getByRole("button", { name: "Move up" }).focus();
      await page.keyboard.press("Enter");

      await expect(page.getByRole("status")).toHaveText("Moved Another.");
      await expect.poll(() => order(page)).toEqual(["Another", long, "A run a worker takes first"]);
      const inRow = await page.evaluate(() => document.activeElement?.closest("li.row.queued")?.querySelector(".title > a")?.textContent ?? null);
      expect(inRow).toBe("Another");
      expect(await page.evaluate(() => document.activeElement?.tagName)).toBe("BUTTON");
    });

    test("a refused move is said in the control plane's words, and the list stays as it was", async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open("/queue", "Queue");

      await row(page, "A run a worker takes first").getByRole("button", { name: "Move up" }).focus();
      await page.keyboard.press("Enter");

      await expect(page.getByRole("status")).toHaveText("A run a worker takes first was not moved: the run is not waiting");
      expect(await order(page)).toEqual([long, "Another", "A run a worker takes first"]);
    });
  });
}

test.describe("the queue on a narrow screen", () => {
  test.use({ viewport: { width: 390, height: 844 } });

  test("a row with a long title wraps it and holds the title, what it waits for and the moves inside the row", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/queue", "Queue");

    await checkContained(page, ".row.queued");
    const link = row(page, long).getByRole("link", { name: long, exact: true });
    const lines = await link.evaluate((el) => el.getBoundingClientRect().height / parseFloat(getComputedStyle(el).lineHeight));
    expect(lines).toBeGreaterThan(1.5);
    // Each of the moves is a control a finger can reach, wholly on the screen.
    for (const box of await row(page, long).getByRole("button").evaluateAll((els) => els.map((el) => el.getBoundingClientRect()))) {
      expect(box.left).toBeGreaterThanOrEqual(0);
      expect(box.right).toBeLessThanOrEqual(390);
    }
  });
});
