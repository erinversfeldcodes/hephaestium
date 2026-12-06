import { expect, test } from "@playwright/test";
import { checkAccessible, checkKeyboard, checkNoSideScroll, checkTheme } from "./checks";
import { eachThemeAndSize, origin, prepare } from "./pages";

// A person whose session has ended is shown a way back in and nothing else, whichever page they
// were on, and a page that is already open says so when it next reads.
eachThemeAndSize("a signed-out person", (theme) => {
  test("is shown the way to sign in and none of the pages, and can reach it by keyboard", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    shown.answers.signOut();
    await page.goto("/");
    const signIn = page.getByRole("link", { name: "Sign in with GitHub" });
    await expect(signIn).toHaveAttribute("href", "/auth/login");
    await expect(page.getByRole("navigation", { name: "Pages" })).toHaveCount(0);
    await expect(page.getByRole("heading", { name: "Board", level: 2 })).toHaveCount(0);
    await shown.answers.quiet();

    expect(await checkKeyboard(page)).toEqual(["a Sign in with GitHub"]);
    await checkTheme(page, theme.shows);
    await checkNoSideScroll(page);
    await checkAccessible(page);
  });

  test("is told on the page they were reading that the session has ended, when it reads again", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open("/runs/w-2", "Finished");
    shown.answers.signOut();

    // The run page reads again when a person cancels, so it reads while signed out.
    await page.getByRole("button", { name: "Cancel review run" }).click();
    await page.getByRole("button", { name: "Yes, cancel it" }).click();
    await expect(page.getByRole("alert").filter({ hasText: "Not cancelled" })).toBeVisible();
    await expect(page.getByRole("alert").filter({ hasText: "sign in again" })).toBeVisible();
    await checkTheme(page, theme.shows);
    await checkNoSideScroll(page);
    await checkAccessible(page);
  });
});
