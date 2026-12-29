// Words written with an input method (#583) — Japanese, Chinese, Korean: the
// Enter that accepts a conversion and the Escape that drops it are the
// method's, on the command line and in every field where they mean something
// too. Composed through the DevTools protocol, which only Chromium has.
import { expect, test, type CDPSession, type Locator, type Page } from "@playwright/test";
import { fakeAiService } from "./ai-fake";
import { clickWorld, enter, logLines, openApp, prompt } from "./support";

test.skip(({ browserName }) => browserName !== "chromium", "composes through Chromium's protocol");

/** A key pressed while a word is composed: its event says so, and has the code 229. */
async function methodKey(cdp: CDPSession, key: string): Promise<void> {
  const event = { key, code: key, windowsVirtualKeyCode: 229 };
  await cdp.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...event });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", ...event });
}

/** Writes `reading` as a word being composed, in the field with the focus. */
async function compose(cdp: CDPSession, reading: string): Promise<void> {
  await cdp.send("Input.imeSetComposition", {
    text: reading,
    selectionStart: reading.length,
    selectionEnd: reading.length,
  });
}

/** Composes `reading`, and accepts it with Enter as `word`; `field` then has `value`. */
async function write(
  cdp: CDPSession,
  field: Locator,
  reading: string,
  word: string,
  value: string,
): Promise<void> {
  await compose(cdp, reading);
  await methodKey(cdp, "Enter");
  // Still being composed: the key did nothing of its own.
  await expect(field).toHaveValue(value.slice(0, value.length - word.length) + reading);
  await cdp.send("Input.insertText", { text: word });
  await expect(field).toHaveValue(value);
}

const commandLine = (page: Page) => page.locator("#command-input");
const editor = (page: Page) => page.getByRole("dialog", { name: "Text editor" });

test("a text of several conversions is written on the command line, and the next Enter submits it", async ({
  page,
}) => {
  await openApp(page);
  const cdp = await page.context().newCDPSession(page);
  await enter(page, "TEXT", "0,0", "10", "0");
  await expect(prompt(page)).toHaveText("Enter text:");
  const logged = await logLines(page).count();
  await commandLine(page).focus();
  await write(cdp, commandLine(page), "にほん", "日本", "日本");
  await write(cdp, commandLine(page), "ちず", "地図", "日本地図");
  // Escape drops the word, not the command.
  await compose(cdp, "え");
  await methodKey(cdp, "Escape");
  await compose(cdp, "");
  await expect(prompt(page)).toHaveText("Enter text:");
  expect(await logLines(page).count()).toBe(logged);
  await expect(commandLine(page)).toHaveValue("日本地図");

  await page.keyboard.press("Enter");
  await expect(logLines(page).last()).toHaveText("Enter text: 日本地図");
});

test("the text editors take a word's Enter and Escape as the word's", async ({ page }) => {
  const canvas = await openApp(page);
  const cdp = await page.context().newCDPSession(page);
  await enter(page, "TEXT", "-60,0", "16", "0", "Hall");
  await enter(page, "TEXTEDIT");
  await clickWorld(page, canvas, -55, 6);
  const line = editor(page).getByRole("textbox", { name: "Text", exact: true });
  await expect(line).toBeFocused();
  await write(cdp, line, "ひろま", "広間", "広間");
  await compose(cdp, "え");
  await methodKey(cdp, "Escape");
  await expect(editor(page)).toBeVisible();
  await compose(cdp, "");
  await page.keyboard.press("Enter");
  await expect(editor(page)).toHaveCount(0);
  await expect(logLines(page).last()).toContainText("広間");

  await enter(page, "MTEXT", "-60,-20", "60,-60");
  const paragraph = page.getByRole("textbox", { name: "Paragraph" });
  await expect(paragraph).toBeFocused();
  await compose(cdp, "ちゅうき");
  await methodKey(cdp, "Escape");
  await expect(editor(page)).toBeVisible();
  await write(cdp, paragraph, "ちゅうき", "注記", "注記");
});

test("a layer's new name is composed in its field", async ({ page }) => {
  await openApp(page);
  const cdp = await page.context().newCDPSession(page);
  await enter(page, "LAYER", "N", "walls", "");
  const layers = page.getByRole("complementary", { name: "Layers" });
  await layers.getByRole("button", { name: "Rename walls" }).click();
  const name = layers.locator("input[name=name]");
  await expect(name).toBeFocused();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.press("Backspace");
  await compose(cdp, "かべ");
  await methodKey(cdp, "Escape");
  await expect(name).toBeVisible();
  await write(cdp, name, "かべ", "壁", "壁");
  await page.keyboard.press("Enter");
  await expect(logLines(page).filter({ hasText: 'Layer "walls" renamed "壁".' })).toHaveCount(1);

  // A field that is chosen from or typed in keeps its word's Escape too.
  await layers.getByRole("button", { name: "Linetype of 壁" }).click();
  const linetype = layers.getByRole("combobox", { name: "Linetype of 壁" });
  await expect(linetype).toBeFocused();
  await compose(cdp, "せん");
  await methodKey(cdp, "Escape");
  await expect(linetype).toBeVisible();
});

test("a request to the AI is sent by the Enter after the word's", async ({ page }) => {
  const service = await fakeAiService(page);
  const email = "drafter@example.com";
  await openApp(page);
  const panel = page.getByTestId("ai-panel");
  await panel.getByLabel("Email").fill(email);
  await panel.getByRole("button", { name: "Email me a sign-in link" }).click();
  await expect(panel.getByTestId("ai-link-sent")).toContainText(email);
  await page.goto("about:blank");
  await page.goto(`./?debug#ai-sign-in=${service.tokenFor(email)}`);
  await expect(page.getByTestId("ai-email")).toHaveText(email);

  const cdp = await page.context().newCDPSession(page);
  const request = panel.locator("#ai-prompt");
  await request.focus();
  await write(cdp, request, "えん", "円", "円");
  await write(cdp, request, "をかく", "を描く", "円を描く");
  await expect(panel.getByTestId("ai-turns")).not.toContainText("円");
  await page.keyboard.press("Enter");
  await expect(panel.getByTestId("ai-turns")).toContainText("円を描く");
});
