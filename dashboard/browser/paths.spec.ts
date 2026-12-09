import { expect, test } from "@playwright/test";
import { checkAccessible, checkKeyboard, checkNoSideScroll, checkTheme } from "./checks";
import { eachThemeAndSize, origin, prepare } from "./pages";

// The paths a ticket may change: the ticket page lists them, a long one wraps inside its own chip and
// never widens the page, and a ticket that waits on another's paths says which ticket holds them and
// which patterns collide. A ticket that names none has no panel. Every control is also walked in
// pages.spec.ts.
const limited = "/tickets/erinversfeldcodes/gazebolang/19";
const held = "/tickets/erinversfeldcodes/gazebolang/20";

eachThemeAndSize("the paths a ticket may change", (theme) => {
  test("are listed, each as it was named, a long one wrapping in its own chip, and are readable", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open(limited, "A ticket limited to the paths it names");

    const panel = page.getByRole("region", { name: "Paths it may change" });
    const list = panel.getByRole("list", { name: "Paths this ticket may change" });
    await expect(list.getByRole("listitem")).toHaveCount(4);
    await expect(list.getByRole("listitem").nth(0)).toHaveText("src/auth/**");
    await expect(list.getByRole("listitem").nth(3)).toContainText("a-very-long-directory-name-that-has-to-wrap");
    await expect(panel).toContainText("refused before the push");
    await expect(panel.getByRole("status")).toHaveCount(0);

    // The long pattern wraps inside its chip: the chip is no wider than the panel, and the page does not scroll.
    const box = await panel.boundingBox();
    const chip = await list.getByRole("listitem").nth(3).boundingBox();
    expect(chip!.x + chip!.width).toBeLessThanOrEqual(box!.x + box!.width + 1);
    await checkNoSideScroll(page);
    await checkTheme(page, theme.shows);
    await checkAccessible(page);
    await checkKeyboard(page);
    expect(shown.answers.unanswered).toEqual([]);
  });

  test("say which ticket holds the path and which patterns collide for a ticket that waits on it", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open(held, "A ticket that waits for the paths of another");

    const panel = page.getByRole("region", { name: "Paths it may change" });
    await expect(panel.getByRole("listitem")).toHaveText(["src/a*"]);
    const status = panel.getByRole("status");
    await expect(status).toContainText("waits for #41");
    await expect(status).toContainText("may change src/auth/**");
    await expect(status).toContainText("this ticket may change src/a*");

    await checkNoSideScroll(page);
    await checkTheme(page, theme.shows);
    await checkAccessible(page);
    expect(shown.answers.unanswered).toEqual([]);
  });

  test("are no panel on a ticket that names none", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open("/tickets/erinversfeldcodes/gazebolang/12", "Teach the parser about guards");

    await expect(page.getByRole("region", { name: "Paths it may change" })).toHaveCount(0);
    expect(shown.answers.unanswered).toEqual([]);
  });
});
