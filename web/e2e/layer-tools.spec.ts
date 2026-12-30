// The layer tools (#213): a layer isolated by picking what is on it and
// the others brought back; a layer frozen from the Layers panel, written
// frozen, not off. A layer set there not to plot (#641): on the screen, not
// in the PDF, and written so.
import { expect, test, type Page } from "@playwright/test";
import {
  clickWorld,
  downloadFrom,
  enter,
  group,
  logLines,
  openApp,
  prompt,
  tableRow,
} from "./support";

const panel = (page: Page) => page.getByRole("complementary", { name: "Layers" });

test("LAYISO isolates a layer by picking, LAYUNISO brings the others back, and a frozen layer stays frozen", async ({
  page,
}) => {
  const canvas = await openApp(page);
  await page.keyboard.press("F7");
  await enter(page, "LA", "N", "walls,doors", "");
  await enter(page, "L", "-100,0", "100,0", "");
  await enter(page, "LA", "S", "walls", "", "L", "-100,40", "100,40", "");
  await enter(page, "LA", "S", "doors", "", "L", "-100,80", "100,80", "");
  await enter(page, "LA", "S", "0", "");

  // Isolated by picking the wall: the others off, walls current.
  await enter(page, "LAYISO");
  await clickWorld(page, canvas, 0, 40);
  await enter(page, "");
  await expect(logLines(page).last()).toHaveText('Layer "walls" is isolated.');
  await enter(page, "SELECT", "ALL", "");
  await expect(logLines(page).last()).toHaveText("1 selected.");
  await page.keyboard.press("Escape");
  await expect(panel(page).getByRole("button", { name: "Switch on doors" })).toBeVisible();

  await enter(page, "LAYUNISO");
  await expect(logLines(page).last()).toHaveText("2 layers restored.");
  await enter(page, "SELECT", "ALL", "");
  await expect(logLines(page).last()).toHaveText("3 selected.");
  await page.keyboard.press("Escape");

  // Frozen from the panel: not shown, and written frozen.
  await panel(page).getByRole("button", { name: "Freeze doors" }).click();
  await expect(logLines(page).filter({ hasText: "1 layer frozen." })).toHaveCount(1);
  await expect(panel(page).getByRole("button", { name: "Thaw doors" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await expect(prompt(page)).toHaveText("Command:");
  await enter(page, "SELECT", "ALL", "");
  await expect(logLines(page).last()).toHaveText("2 selected.");
  await page.keyboard.press("Escape");
  const file = await downloadFrom(page, () => enter(page, "DXFOUT"));
  const doors = tableRow(file.text, "LAYER", "doors");
  expect([group(doors, 70), group(doors, 62)]).toEqual(["1", "7"]);
});

test("a layer set not to plot from the Layers panel is on the screen and not in the PDF", async ({
  page,
}) => {
  await openApp(page);
  await enter(page, "LA", "N", "guides", "C", "1", "guides", "S", "guides", "");
  await enter(page, "L", "0,0", "100,0", "", "LA", "S", "0", "", "L", "0,50", "100,50", "");
  // Drawn in colour, the guide is the one red thing on the page.
  const plot = () => downloadFrom(page, () => enter(page, "PLOT", "A4", "E", "Fit", "Y", "C"));
  const RED = "\n1 0 0 RG ";
  expect((await plot()).text).toContain(RED);

  const button = panel(page).getByRole("button", { name: "Do not plot guides" });
  await expect(button).toHaveAttribute("aria-pressed", "true");
  await button.click();
  await expect(logLines(page).filter({ hasText: "1 layer set not to plot." })).toHaveCount(1);
  const off = panel(page).getByRole("button", { name: "Plot guides", exact: true });
  await expect(off).toHaveAttribute("aria-pressed", "false");
  await expect(prompt(page)).toHaveText("Command:");
  expect((await plot()).text).not.toContain(RED);
  await enter(page, "SELECT", "ALL", "");
  await expect(logLines(page).last()).toHaveText("2 selected.");
  await page.keyboard.press("Escape");
  const file = await downloadFrom(page, () => enter(page, "DXFOUT"));
  expect(group(tableRow(file.text, "LAYER", "guides"), 290)).toBe("0");

  await off.click();
  await expect(logLines(page).filter({ hasText: "1 layer set to plot." })).toHaveCount(1);
  expect((await plot()).text).toContain(RED);
});

test("LAYER's options are read whole, and so are a layer's values in the panel", async ({
  page,
}) => {
  await openApp(page);
  await enter(page, "LA", "N", "outline", "LW", "0.5", "outline");
  await expect(prompt(page)).toContainText("/Plot/NOPlot/");
  const sideways = await page
    .getByTestId("command-scroll")
    .evaluate((scroller) => scroller.scrollWidth - scroller.clientWidth);
  expect(sideways).toBe(0);
  await enter(page, "");
  const right = async (what: ReturnType<typeof panel>) => {
    const box = await what.boundingBox();
    return (box?.x ?? 0) + (box?.width ?? 0);
  };
  const lineweight = panel(page).getByRole("button", { name: "Lineweight of outline" });
  expect(await right(lineweight)).toBeLessThanOrEqual(await right(panel(page)));
});
