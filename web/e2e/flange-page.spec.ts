// The flange page beside the app: numbers in, a DXF out, and the same
// flange opened in the app. What a search engine reads of it is held by
// site-pages.spec.ts.
import { expect, test, type Page } from "@playwright/test";
import {
  autosaved,
  downloadFrom,
  enter,
  logLines,
  prompt,
  recordRequests,
  withoutFilePickers,
} from "./support";

const PAGE = "./flange-dxf-generator/";
const circlesIn = (dxf: string): number => dxf.split(/\r?\n/).filter((l) => l === "CIRCLE").length;
const downloadButton = (page: Page) => page.getByRole("button", { name: "Download DXF" });

test("five numbers make a DXF of the cuts alone, and nothing is sent", async ({ page }) => {
  await page.addInitScript(() => {
    const seen: string[] = [];
    (window as unknown as { violations: string[] }).violations = seen;
    document.addEventListener("securitypolicyviolation", (event) =>
      seen.push(`${event.violatedDirective} ${event.blockedURI}`),
    );
  });
  const requests = recordRequests(page);
  await page.goto(PAGE);
  await page.getByLabel("Outside diameter").fill("165");
  await page.getByLabel("Bore (centre hole)").fill("60");
  await page.getByLabel("Bolt circle diameter (PCD)").fill("125");
  await page.getByLabel("Number of holes").fill("4");
  await page.getByLabel("Hole diameter").fill("18");
  await expect(page.locator("#preview circle.cut")).toHaveCount(5);
  await expect(page.locator("#figures")).toContainText("6 pierces");

  const file = await downloadFrom(page, () => downloadButton(page).click());
  expect(file.name).toBe("flange-od165-id60-pcd125-4x18-mm.dxf");
  expect(circlesIn(file.text)).toBe(6);
  await expect(page.getByRole("status")).toHaveText("The file is in your downloads.");
  // A second file from the same page.
  await page.getByLabel("Number of holes").fill("6");
  expect(circlesIn((await downloadFrom(page, () => downloadButton(page).click())).text)).toBe(8);

  const origin = new URL(page.url()).origin;
  for (const request of requests.filter(({ url }) => !url.startsWith("blob:"))) {
    expect(new URL(request.url).origin, request.url).toBe(origin);
    expect(request.method, request.url).toBe("GET");
  }
  expect(
    await page.evaluate(() => (window as unknown as { violations: string[] }).violations),
  ).toEqual([]);
});

test("numbers that make no flange say why and give no file", async ({ page }) => {
  await page.goto(PAGE);
  await page.getByLabel("Hole diameter").fill("60");
  await expect(page.getByRole("status")).toContainText("run into each other");
  await expect(downloadButton(page)).toBeDisabled();
  await expect(page.getByRole("link", { name: "Edit it in CadSlate2D" })).toBeHidden();
  await page.getByLabel("Hole diameter").fill("");
  await expect(page.getByRole("status")).toContainText("Enter the hole diameter");
  await page.getByLabel("Hole diameter").fill("12");
  await expect(downloadButton(page)).toBeEnabled();
});

test("the unit changes the example, and never the user's own numbers", async ({ page }) => {
  await page.goto(PAGE);
  await page.getByLabel("Inches").check();
  await expect(page.getByLabel("Outside diameter")).toHaveValue("6");
  await page.getByLabel("Outside diameter").fill("7");
  await page.getByLabel("Millimetres").check();
  await expect(page.getByLabel("Outside diameter")).toHaveValue("7");
});

test("back from the app, the page shows, opens, and refuses what its fields say", async ({
  page,
}) => {
  await page.goto(PAGE);
  const edit = page.getByRole("link", { name: "Edit it in CadSlate2D" });
  await page.getByLabel("Outside diameter").fill("300");
  await edit.click();
  await expect(prompt(page)).toHaveText("Command:");
  await page.goBack();
  // The browser fills the field in again; the rest has to follow it.
  await expect(page.getByLabel("Outside diameter")).toHaveValue("300");
  await expect(edit).toHaveAttribute("href", "../#flange=300,50,110,8,12,mm");
  await expect(page.locator("#figures")).toContainText("Cut length 1401.2 mm");

  await page.getByLabel("Outside diameter").fill("100");
  await page.getByRole("link", { name: "Commands" }).click();
  await page.waitForURL("**/commands/");
  await page.goBack();
  await expect(page.getByLabel("Outside diameter")).toHaveValue("100");
  await expect(page.getByRole("status")).toContainText("break the outside edge");
  await expect(downloadButton(page)).toBeDisabled();
});

test("a flange changed on the page and opened again is the one drawn", async ({ page }) => {
  await withoutFilePickers(page);
  await page.goto(PAGE);
  const edit = page.getByRole("link", { name: "Edit it in CadSlate2D" });
  await edit.click();
  await expect(logLines(page).filter({ hasText: "CIRCLE" }).first()).toBeAttached();
  // Past the autosave's pause: the first flange is not kept in the way.
  await page.waitForTimeout(1500);
  await page.goto(PAGE);
  await page.getByLabel("Number of holes").fill("6");
  await edit.click();
  await expect(logLines(page).filter({ hasText: "CIRCLE" }).first()).toBeAttached();
  await expect(page.getByTestId("recovery")).toHaveCount(0);
  const file = await downloadFrom(page, () => enter(page, "DXFOUT"));
  expect(circlesIn(file.text)).toBe(8);
});

test("a kept drawing is offered before the flange, and says what becomes of it", async ({
  page,
}) => {
  await withoutFilePickers(page);
  await page.goto("./");
  await expect(prompt(page)).toHaveText("Command:");
  await enter(page, "LINE", "0,0", "100,50", "");
  await autosaved(page, "AcDbLine");
  await page.goto(PAGE);
  await page.getByRole("link", { name: "Edit it in CadSlate2D" }).click();
  const offer = page.getByTestId("recovery");
  await expect(offer).toContainText("The part you asked for has not been drawn.");
  await offer.getByRole("button", { name: "Discard" }).click();
  await expect(logLines(page).filter({ hasText: "CIRCLE" }).first()).toBeAttached();
  const file = await downloadFrom(page, () => enter(page, "DXFOUT"));
  expect(circlesIn(file.text)).toBe(10);
});

test("the flange opens in the app, where it can be changed and saved", async ({ page }) => {
  await withoutFilePickers(page);
  await page.goto(PAGE);
  await page.getByLabel("Number of holes").fill("6");
  await page.getByRole("link", { name: "Edit it in CadSlate2D" }).click();
  await expect(logLines(page).filter({ hasText: "CIRCLE" }).first()).toBeAttached();
  await expect(prompt(page)).toHaveText("Command:");
  expect(new URL(page.url()).hash).toBe("");
  await enter(page, "CIRCLE", "0,0", "35");
  const file = await downloadFrom(page, () => enter(page, "DXFOUT"));
  // Six holes, the bore, the outside, and the circle just drawn.
  expect(circlesIn(file.text)).toBe(9);
});
