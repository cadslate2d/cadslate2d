// Paper space (#193): a layout made and drafted on, the model untouched;
// the tabs go between spaces and keep each one's view; MSPACE works the
// model through a viewport and PSPACE hands it the view.
import { expect, test, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import {
  chooseFile,
  downloadFrom,
  enter,
  entities,
  fixturePath,
  logLines,
  openApp,
  prompt,
} from "./support";

const tab = (page: Page, name: string) =>
  page.getByRole("navigation", { name: "Layouts" }).getByRole("button", { name, exact: true });
const space = (page: Page) => page.getByTestId("space");

test("drafting on a layout leaves the model as it was, and the tabs go between them", async ({
  page,
}) => {
  await openApp(page);
  await enter(page, "L", "0,0", "100,0", "");
  await expect(tab(page, "Model")).toHaveAttribute("aria-pressed", "true");
  await expect(space(page)).toHaveText("MODEL");

  await page.getByRole("button", { name: "New layout" }).click();
  await expect(prompt(page)).toHaveText("Enter name for the new layout:");
  await enter(page, "Sheet");
  await expect(logLines(page).last()).toHaveText('Layout "Sheet" made.');
  await expect(tab(page, "Sheet")).toHaveAttribute("aria-pressed", "true");
  await expect(tab(page, "Model")).toHaveAttribute("aria-pressed", "false");
  await expect(space(page)).toHaveText("PAPER");

  // Drafted on the sheet: a title line and a viewport onto the model.
  await enter(page, "L", "20,20", "400,20", "");
  await enter(page, "MVIEW", "20,40", "400,280");
  await expect(logLines(page).last()).toContainText("Viewport at 3.8:1 of the model.");

  // Back on the model: its one line, and the sheet's are not there.
  await tab(page, "Model").click();
  await expect(space(page)).toHaveText("MODEL");
  await enter(page, "SELECT", "ALL", "");
  await expect(logLines(page).last()).toHaveText("1 selected.");
  await page.keyboard.press("Escape");

  // Through the viewport, the model is worked; PSPACE returns.
  await tab(page, "Sheet").click();
  await expect(space(page)).toHaveText("PAPER");
  await space(page).click();
  await expect(logLines(page).filter({ hasText: "Command: MSPACE" })).toHaveCount(1);
  await expect(space(page)).toHaveText("MODEL");
  await enter(page, "L", "0,50", "100,50", "");
  await space(page).click();
  await expect(space(page)).toHaveText("PAPER");

  // Saved: two lines in the model, the sheet's line and viewport in its block.
  const file = await downloadFrom(page, () => enter(page, "DXFOUT"));
  expect(entities(file.text, "LINE")).toHaveLength(2);
  expect(entities(file.text, "LINE", "BLOCKS")).toHaveLength(1);
  // Before the viewport, the paper's own (#631).
  expect(entities(file.text, "VIEWPORT", "BLOCKS")).toHaveLength(2);
});

test("a layout with two viewports at different scales is drawn, the model through each", async ({
  page,
  browserName,
}) => {
  test.skip(browserName !== "chromium", "baselines are compared in Chromium only");
  await openApp(page);
  await page.keyboard.press("F7");
  // The model: a square with a cross, 100 across.
  await enter(page, "REC", "0,0", "100,100");
  await enter(page, "L", "0,0", "100,100", "", "L", "0,100", "100,0", "");
  await enter(page, "C", "50,50", "20");
  await enter(page, "LAYOUT", "N", "Sheet");
  // Two viewports on the sheet: one fitted, one at half the size.
  await enter(page, "MVIEW", "20,20", "220,220", "MVIEW", "250,20", "350,120");
  await enter(page, "L", "20,250", "350,250", "");
  await enter(page, "ZOOM", "E");
  await page.mouse.move(5, 5);
  await expect(page).toHaveScreenshot("layout-two-viewports.png", {
    clip: await clipOfCanvas(page),
    maxDiffPixelRatio: 0.002,
  });
});

// #401: a layout with no viewport is paper all the same: its own line is
// drawn, and nothing of the model, which no viewport shows.
test("a layout with no viewport draws its own objects and none of the model", async ({
  page,
  browserName,
}) => {
  test.skip(browserName !== "chromium", "baselines are compared in Chromium only");
  await openApp(page);
  await page.keyboard.press("F7");
  // The model: a cross, 400 across, which would fill the sheet.
  await enter(page, "L", "0,0", "400,280", "", "L", "0,280", "400,0", "");
  await enter(page, "LAYOUT", "N", "Sheet");
  await enter(page, "L", "20,250", "350,250", "");
  await enter(page, "ZOOM", "E");
  await page.mouse.move(5, 5);
  await expect(page).toHaveScreenshot("layout-without-viewport.png", {
    clip: await clipOfCanvas(page),
    maxDiffPixelRatio: 0.002,
  });
});

/** The canvas's rectangle on the page, for a screenshot of it alone. */
async function clipOfCanvas(
  page: Page,
): Promise<{ x: number; y: number; width: number; height: number }> {
  const box = await page.locator("canvas").boundingBox();
  if (!box) throw new Error("no canvas");
  return { x: box.x, y: box.y, width: box.width, height: box.height };
}

// #194: the layouts fixture's Layout1 — an A3 sheet with a viewport onto
// the model at 0.95 and a title line — plots as a page of the sheet: the
// title line at one to one, the model line through the viewport at its
// scale, inside a clip to the frame.
test("PLOT on a layout plots its sheet, its viewport clipped at its scale, and its title line", async ({
  page,
}) => {
  await openApp(page);
  await chooseFile(page, () => enter(page, "OPEN"), {
    name: "layouts.dxf",
    mimeType: "application/dxf",
    buffer: readFileSync(fixturePath("valid/layouts.dxf")),
  });
  await expect(logLines(page).filter({ hasText: "Imported 3 lines, 1 viewport." })).toHaveCount(1);
  await page.getByRole("button", { name: "Dismiss the import report" }).click();
  await tab(page, "Layout1").click();
  await expect(space(page)).toHaveText("PAPER");
  await enter(page, "PLOT");
  await expect(prompt(page)).toHaveText("Paper size or [A4/A3/A2/A1/A0/Letter/Tabloid] <A3>:");
  const file = await downloadFrom(page, () => enter(page, "", "", "", "", "", ""));
  expect(file.name).toBe("layouts-Layout1.pdf");
  expect(file.text).toContain("/MediaBox [0 0 1190.551 841.89]");
  // The title line from (10, 10) to (287, 10), in points: the paper's origin
  // is 7.5 mm and 20 mm in from the sheet's corner, at its margins (#630).
  expect(file.text).toContain("\n49.606 85.039 m\n834.803 85.039 l\n");
  // The viewport's frame as a clip, and the model's line through it.
  expect(file.text).toContain("\nq\n49.606 85.039 785.197 538.583 re W n\n");
  expect(file.text).toContain("\n307.559 287.008 m\n576.85 287.008 l\n");
  await expect(logLines(page).last()).toHaveText(
    'Plotting the sheet of layout "Layout1" on A3, at 1:1.',
  );
});

// #208, #628: the same sheet with its paper held the other way: an upright
// page, its margins gone round, the title line still level; the choice kept
// on the layout.
test("PLOT holds a layout's paper the other way when asked, and keeps the setting", async ({
  page,
}) => {
  await openApp(page);
  await chooseFile(page, () => enter(page, "OPEN"), {
    name: "layouts.dxf",
    mimeType: "application/dxf",
    buffer: readFileSync(fixturePath("valid/layouts.dxf")),
  });
  await page.getByRole("button", { name: "Dismiss the import report" }).click();
  await tab(page, "Layout1").click();
  await enter(page, "PLOT", "", "", "");
  await expect(prompt(page)).toHaveText("Plot rotation in degrees <0>:");
  const file = await downloadFrom(page, () => enter(page, "90", "", ""));
  expect(file.text).toContain("/MediaBox [0 0 841.89 1190.551]");
  expect(file.text).toContain("\n85.039 49.606 m\n870.236 49.606 l\n");
  await expect(logLines(page).last()).toHaveText(
    'Plotting the sheet of layout "Layout1" on A3, at 1:1, turned 90°.',
  );
  // Kept on the layout: the next PLOT offers it, and the saved file has it.
  await enter(page, "PLOT", "", "", "");
  await expect(prompt(page)).toHaveText("Plot rotation in degrees <90>:");
  await page.keyboard.press("Escape");
  const saved = await downloadFrom(page, () => enter(page, "DXFOUT"));
  expect(saved.text).toContain("\n  1\nLayout1\n");
  expect(saved.text).toContain("\n 73\n1\n");
});
