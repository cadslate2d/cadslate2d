// User aliases and settings (#186): an alias defined through ALIASEDIT is
// kept across a reload and used; a conflict is refused by name; the toggles
// come up as last left; the theme chosen in the settings panel stays.
import { expect, test, type Locator, type Page } from "@playwright/test";
import { chooseMenu, enter, logLines, openApp, pixelsAround, prompt } from "./support";

const editor = (page: Page) => page.getByRole("dialog", { name: "Text editor" });
const field = (page: Page) => page.getByRole("textbox", { name: "Paragraph" });
const toggle = (page: Page, label: string) =>
  page.getByRole("button", { name: new RegExp(`^${label}`) });

test("an alias defined in the editor is kept across a reload and used; a conflict is refused", async ({
  page,
}) => {
  await openApp(page);
  await enter(page, "ALIASEDIT");
  await expect(editor(page)).toBeVisible();
  await field(page).fill("LL, LAYER\nE, LINE");
  await page.keyboard.press("Control+Enter");
  await expect(logLines(page).last()).toHaveText("1 alias defined.");
  await expect(
    logLines(page).filter({ hasText: 'Line 2: "E" is a built-in command name or alias.' }),
  ).toHaveCount(1);

  await page.reload();
  await openApp(page);
  await enter(page, "LL");
  await expect(prompt(page)).toContainText("Press Enter to finish or [?/New/Set");
  await page.keyboard.press("Escape");
  await enter(page, "E");
  await expect(prompt(page)).toContainText("Select objects");
});

test("the toggles come up as last left", async ({ page }) => {
  await openApp(page);
  await expect(toggle(page, "GRID")).toHaveAttribute("aria-pressed", "true");
  await expect(toggle(page, "ORTHO")).toHaveAttribute("aria-pressed", "false");
  await page.keyboard.press("F7");
  await page.keyboard.press("F8");
  await expect(toggle(page, "GRID")).toHaveAttribute("aria-pressed", "false");
  await expect(toggle(page, "ORTHO")).toHaveAttribute("aria-pressed", "true");

  await page.reload();
  await openApp(page);
  await expect(toggle(page, "GRID")).toHaveAttribute("aria-pressed", "false");
  await expect(toggle(page, "ORTHO")).toHaveAttribute("aria-pressed", "true");
  await expect(toggle(page, "OSNAP")).toHaveAttribute("aria-pressed", "true");
});

// The drawing area follows the theme chosen, not the one left: the canvas
// reads its colours from the page, which must have the new theme first.
test("the drawing area takes the theme chosen, at once and after a reload", async ({ page }) => {
  const canvas = await openApp(page);
  await page.keyboard.press("F7");
  const background = async () => {
    // A patch of empty canvas, away from the crosshair.
    await page.mouse.move(2, 2);
    const light = await pixelsAround(
      page,
      canvas,
      { x: 150, y: 120 },
      { width: 3, height: 3 },
      ([red, green, blue]) => red > 200 && green > 200 && blue > 200,
    );
    const dark = await pixelsAround(
      page,
      canvas,
      { x: 150, y: 120 },
      { width: 3, height: 3 },
      ([red, green, blue]) => red < 60 && green < 60 && blue < 60,
    );
    return light === 36 ? "light" : dark === 36 ? "dark" : "mixed";
  };
  await expect.poll(background).toBe("dark");
  const choose = async (theme: "light" | "dark") => {
    await enter(page, "SETTINGS");
    const panel = page.getByRole("dialog", { name: "Settings" });
    await panel.getByLabel("Theme").selectOption(theme);
    await panel.getByRole("button", { name: "Close" }).click();
  };
  await choose("light");
  await expect.poll(background).toBe("light");
  await choose("dark");
  await expect.poll(background).toBe("dark");
  await choose("light");
  await page.reload();
  await openApp(page);
  await expect.poll(background).toBe("light");
});

test("the settings panel sets the theme, the unit, and the autosave delay, and they stay", async ({
  page,
}) => {
  await openApp(page);
  await enter(page, "SETTINGS");
  const panel = page.getByRole("dialog", { name: "Settings" });
  await expect(panel).toBeVisible();
  await panel.getByLabel("Theme").selectOption("light");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await panel.getByLabel("Drawing unit").selectOption("mm");
  await expect(logLines(page).last()).toContainText("The drawing is in millimetres.");
  // Typed key by key, the field takes them (#411).
  await panel.getByLabel("Autosave after (seconds)").click();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.type("3");
  await expect(panel.getByLabel("Autosave after (seconds)")).toHaveValue("3");
  // A checkbox focused takes no keys of its own: F7 still turns the grid.
  const grid = await toggle(page, "GRID").getAttribute("aria-pressed");
  await panel.getByRole("checkbox").first().focus();
  await page.keyboard.press("F7");
  await expect(toggle(page, "GRID")).not.toHaveAttribute("aria-pressed", grid ?? "");
  await page.keyboard.press("F7");
  // Enter on the button focused presses it.
  await panel.getByRole("button", { name: "Close" }).focus();
  await page.keyboard.press("Enter");
  await expect(panel).toHaveCount(0);

  await page.reload();
  await openApp(page);
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await chooseMenu(page, "Tools", "Options...");
  await expect(panel.getByLabel("Drawing unit")).toHaveValue("mm");
  await expect(panel.getByLabel("Autosave after (seconds)")).toHaveValue("3");
  // The restored unit is the drawing's: a typed length converts.
  await panel.getByRole("button", { name: "Close" }).click();
  await enter(page, "L", "0,0", "2cm,0", "");
  await expect(prompt(page)).toHaveText("Command:");
});

// The fields wrote back the nearest number they took at every key, and the
// rest was typed after it: 0.5 became 0.15 (#582). Typed keys show it, and
// `fill` does not.
test("a number field takes what is typed, and holds it to its limits at the end", async ({
  page,
}) => {
  await openApp(page);
  await enter(page, "SETTINGS");
  const panel = page.getByRole("dialog", { name: "Settings" });
  const autosave = panel.getByLabel("Autosave after (seconds)");
  const side = panel.getByLabel("Pictures at most (pixels)");
  const type = async (field: Locator, text: string) => {
    await field.click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.press("Backspace");
    await expect(field).toHaveValue("");
    await page.keyboard.type(text);
  };
  for (const text of ["0.5", "0.25", "3", "12.5"]) {
    await type(autosave, text);
    await expect(autosave).toHaveValue(text);
  }
  await type(side, "1024");
  await expect(side).toHaveValue("1024");

  // Beyond the limits, the nearest within them once the field is left, or on Enter.
  await type(autosave, "0");
  await expect(autosave).toHaveValue("0");
  await page.keyboard.press("Tab");
  await expect(autosave).toHaveValue("0.1");
  await type(side, "99999");
  await page.keyboard.press("Enter");
  await expect(side).toHaveValue("8192");
  // Nothing typed is nothing changed.
  await type(side, "");
  await page.keyboard.press("Tab");
  await expect(side).toHaveValue("8192");
  // An arrow key steps the number that is there.
  await side.focus();
  await page.keyboard.press("ArrowDown");
  await expect(side).toHaveValue("7936");

  // What the fields say is what is kept.
  await type(autosave, "0.5");
  await panel.getByRole("button", { name: "Close" }).click();
  await page.reload();
  await openApp(page);
  await enter(page, "SETTINGS");
  await expect(autosave).toHaveValue("0.5");
  await expect(side).toHaveValue("7936");
});
