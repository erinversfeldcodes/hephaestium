import { expect, test } from "@playwright/test";
import { checkAccessible, checkKeyboard, checkNoSideScroll, checkTheme, tabTo } from "./checks";
import { eachThemeAndSize, origin, prepare } from "./pages";
import { question } from "../src/fixtures";

// The panel for a ticket that failed is the one place the gate's output, the stripe and the label
// command are shown. The ticket page's own controls are walked in pages.spec.ts; what is checked
// here is what is particular to this panel, in each theme and at each width.
const failed = "/tickets/erinversfeldcodes/gazebolang/14";

eachThemeAndSize("a failed ticket's panel", (theme) => {
  test("is first on the page, shows the gate's output, and is readable and keyboard-reachable", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open(failed, "A ticket whose runs failed");

    const panel = page.getByRole("region", { name: "Failed at a gate: format-rust" });
    await expect(panel).toBeVisible();
    await expect(panel.getByLabel("Output of format-rust")).toContainText("cargo fmt --check exited with code 1");
    await expect(panel.getByLabel("Label command", { exact: true })).toContainText("--add-label heph:ready");
    // The panel is above every other panel of the page.
    const panelTop = (await panel.boundingBox())!.y;
    const others = await page.locator("main section.panel").evaluateAll((nodes) => nodes.map((n) => n.getBoundingClientRect().top + window.scrollY));
    for (const top of others) expect(top).toBeGreaterThan(panelTop);

    await checkTheme(page, theme.shows);
    await checkNoSideScroll(page);
    await checkAccessible(page);
    await checkKeyboard(page);

    await tabTo(page, "Copy label command");
    await expect(page.getByRole("button", { name: "Copy label command" })).toBeFocused();
    expect(shown.answers.unanswered).toEqual([]);
  });

  test("links the branch and the pull request, and says why the run failed", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open(failed, "A ticket whose runs failed");

    const panel = page.getByRole("region", { name: "Failed at a gate: format-rust" });
    await expect(panel).toContainText("the format-rust gate failed");
    await expect(panel.getByRole("link", { name: /Open the branch/ })).toHaveAttribute("href", /\/tree\/heph\/14-format$/);
    await expect(panel.getByRole("link", { name: /Open the pull request/ })).toHaveAttribute("href", /\/pull\/14$/);
    expect(shown.answers.unanswered).toEqual([]);
  });
});

// A question waits on ticket 12: the agent's recommended answer is shown, and one press sends
// exactly that text, as the person who is signed in.
const asked = "/tickets/erinversfeldcodes/gazebolang/12";

eachThemeAndSize("a ticket with a question", (theme) => {
  test("shows what the question is about and the recommended answer, and sends exactly that answer from the keyboard", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open(asked, "Teach the parser about guards");

    const panel = page.getByRole("region", { name: "Needs your answer" });
    await expect(panel).toContainText("About the requirement");
    await expect(panel).toContainText(question.about!);
    await expect(panel).toContainText(question.recommended!);
    await checkAccessible(page);
    await checkNoSideScroll(page);

    await tabTo(page, "Send this answer");
    const sent = page.waitForRequest((request) => request.method() === "POST" && request.url().endsWith("/reply"));
    await page.keyboard.press("Enter");
    expect(((await sent).postDataJSON() as { body: string }).body).toBe(question.recommended);
    await expect(page.getByRole("status")).toContainText("Sent.");
    expect(shown.answers.unanswered).toEqual([]);
  });
});

// A pull request settle handed to a person is on the board under "Needs you", and its page says what
// was asked and answers it, from the keyboard, in each theme and at each width.
const handed = "/tickets/erinversfeldcodes/gazebolang/22";

eachThemeAndSize("a ticket whose pull request was handed to a person", (theme) => {
  test("is under Needs you on the board, and not among what shipped", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open("/board", "Board");

    const row = page.getByRole("row").filter({ hasText: "A ticket whose pull request was handed to a person" });
    await expect(row).toHaveAttribute("data-needs", "hand_over");
    await expect(row).toContainText("Handed over: preview was not revised");
    const section = page.getByRole("region", { name: /Needs you/ });
    await expect(section.getByRole("row").filter({ hasText: "A ticket whose pull request was handed to a person" })).toHaveCount(1);
    expect(shown.answers.unanswered).toEqual([]);
  });

  test("says what is asked, is readable, and is answered from the keyboard", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open(handed, "A ticket whose pull request was handed to a person");

    const panel = page.getByRole("region", { name: "Handed over to you" });
    await expect(panel).toContainText("the machine ran out of memory");
    await expect(panel).toContainText("preview");
    await checkTheme(page, theme.shows);
    await checkNoSideScroll(page);
    await checkAccessible(page);

    await tabTo(page, "Confirm the explanation");
    const sent = page.waitForRequest((request) => request.method() === "POST" && request.url().endsWith("/reply"));
    await page.keyboard.press("Enter");
    expect((await sent).postDataJSON()).toEqual({ hand_over: "confirm", body: "" });
    await expect(page.getByRole("status")).toContainText("Confirmed.");
    expect(shown.answers.unanswered).toEqual([]);
  });

  test("sends the reason with a wrong answer", async ({ page }) => {
    const shown = await prepare(page, origin, theme);
    await shown.open(handed, "A ticket whose pull request was handed to a person");

    await page.getByRole("textbox", { name: "Why it is wrong" }).fill("The job is small.");
    const sent = page.waitForRequest((request) => request.method() === "POST" && request.url().endsWith("/reply"));
    await page.getByRole("button", { name: "Say it is wrong" }).click();
    expect((await sent).postDataJSON()).toEqual({ hand_over: "wrong", body: "The job is small." });
    await expect(page.getByRole("status")).toContainText("will be revised");
    expect(shown.answers.unanswered).toEqual([]);
  });
});
