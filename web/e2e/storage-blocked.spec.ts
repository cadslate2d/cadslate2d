// A browser set to keep no site data (#581): every kind of storage throws a
// SecurityError. The program starts and draws; it only forgets the panels
// shown, the settings, and the drawing left behind.
import { expect, test, type Page } from "@playwright/test";
import { chooseMenu, downloadFrom, enter, lines, openApp, prompt } from "./support";

/** Runs in the page before the app: what Chrome does when a site may keep nothing. */
function blockStorage(): void {
  const refuse = () => {
    throw new DOMException("Access is denied for this document.", "SecurityError");
  };
  for (const name of ["localStorage", "sessionStorage"])
    Object.defineProperty(window, name, { configurable: true, get: refuse });
  IDBFactory.prototype.open = refuse;
  if ("LockManager" in window)
    LockManager.prototype.request = () =>
      Promise.reject(new DOMException("The request was denied.", "SecurityError"));
}

const panel = (page: Page) => page.getByRole("complementary", { name: "Layers" });

test("with the browser's storage blocked, the program starts and draws", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  await page.addInitScript(blockStorage);
  // In millimetres: the unitless drawing of the other flows is a kept setting.
  await openApp(page, { millimetres: true });
  expect(
    await page.evaluate(() => {
      try {
        return typeof window.localStorage;
      } catch (error) {
        return (error as DOMException).name;
      }
    }),
  ).toBe("SecurityError");

  await enter(page, "L", "0,0", "100,50", "");
  await expect(prompt(page)).toHaveText("Command:");

  // A panel is hidden and shown, and the column widened, for this visit.
  await expect(panel(page)).toBeVisible();
  await chooseMenu(page, "View", "Layers Panel");
  await expect(panel(page)).toHaveCount(0);
  await chooseMenu(page, "View", "Layers Panel");
  await expect(panel(page)).toBeVisible();
  const edge = page.getByRole("separator", { name: "Panel width" });
  const before = (await panel(page).boundingBox())?.width ?? 0;
  await edge.focus();
  await page.keyboard.press("ArrowLeft");
  await expect
    .poll(async () => (await panel(page).boundingBox())?.width ?? 0)
    .toBeGreaterThan(before);

  // A setting changes, and the autosave's pause goes by with nowhere to keep to.
  const ortho = page
    .getByRole("contentinfo", { name: "Status bar" })
    .getByRole("button", { name: "ORTHO", exact: true });
  await ortho.click();
  await expect(ortho).toHaveAttribute("aria-pressed", "true");
  await page.waitForTimeout(1500);

  const file = await downloadFrom(page, () => enter(page, "DXFOUT"));
  expect(lines(file.text)).toEqual([[0, 0, 100, 50]]);
  expect(errors).toEqual([]);
});
