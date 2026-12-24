// Takes the tutorial's pictures by doing what its chapters say (site/lesson.ts),
// in the app as a newcomer finds it: each shows what the reader has at that
// place in the text. Look at them before committing them.
import { readFileSync } from "node:fs";
import { expect, test, type Locator, type Page } from "@playwright/test";
import { enter, mapping, openApp, settle } from "../e2e/support";
import { agrees, lessonOf, type Shot, type Step } from "../site/lesson";
import { PAGES } from "../site-pages";

const root = new URL("../../", import.meta.url);
/** A small laptop's. */
const WINDOW = { width: 1280, height: 760 };

/**
 * Where the view has each place of the drawing, read once after each ZOOM,
 * and between commands: during one, the readout it is read from follows
 * ORTHO and the snaps.
 */
const views = new WeakMap<Page, Awaited<ReturnType<typeof mapping>>>();

async function pointAt(page: Page, canvas: Locator, x: number, y: number): Promise<void> {
  const view = views.get(page) ?? (await mapping(page, canvas));
  views.set(page, view);
  const place = view(x, y);
  const area = await canvas.boundingBox();
  const inside =
    area &&
    place.x > area.x &&
    place.x < area.x + area.width &&
    place.y > area.y &&
    place.y < area.y + area.height;
  if (!inside) throw new Error(`${x},${y} is off the screen`);
  await page.mouse.move(place.x, place.y);
  await settle(page);
}

async function perform(page: Page, canvas: Locator, step: Step): Promise<void> {
  if (step.pointer) {
    await pointAt(page, canvas, step.pointer.x, step.pointer.y);
    if (step.pointer.does === "click") {
      await page.mouse.down();
      await page.mouse.up();
    }
  } else if (step.typed === "Escape" || step.typed === "F8") await page.keyboard.press(step.typed);
  else await enter(page, step.typed ?? "");
  // What moves the view, or shows another drawing or sheet of it.
  if (/^(ZOOM|NEW|LAYOUT|SHEETLAYOUT|MODEL|MSPACE|PSPACE)$/.test(step.typed ?? ""))
    views.delete(page);
  await settle(page);
  const asks = (await page.getByTestId("prompt").textContent()) ?? "";
  const { says } = step;
  if (says !== undefined && !agrees(says, asks)) {
    const said = (await page.getByTestId("log-line").last().textContent()) ?? "";
    if (!agrees(says, said))
      throw new Error(`${step.shown}: the page says “${says}”, the app “${said}” and “${asks}”`);
  }
  if (asks === "Command:" && !views.has(page)) views.set(page, await mapping(page, canvas));
}

async function open(page: Page, file: string): Promise<void> {
  const chooser = page.waitForEvent("filechooser");
  await enter(page, "OPEN");
  await (await chooser).setFiles(new URL(`docs/tutorial/${file}`, root).pathname);
  await expect(page.getByRole("contentinfo", { name: "Status bar" })).toContainText(file);
  // As the page tells its reader: it lies over the drawing.
  await page.getByRole("button", { name: "Dismiss the import report" }).click();
  views.delete(page);
}

/** The window, and the Layers panel in it, tall enough for a few more rows. */
async function showAllLayers(page: Page): Promise<void> {
  await page.setViewportSize({ ...WINDOW, height: 900 });
  const divider = page.getByRole("separator", { name: /^Height of Layers and/ });
  await divider.focus();
  for (let press = 0; press < 5; press += 1) await page.keyboard.press("ArrowDown");
  await divider.blur();
}

async function take(page: Page, canvas: Locator, shot: Shot): Promise<void> {
  // The pointer is out of the picture unless it is what the picture shows.
  await page.mouse.move(2, 2);
  let whole = false;
  for (const direction of shot.directions) {
    const [, x, y] = /^hover (-?[\d.]+),(-?[\d.]+)$/.exec(direction) ?? [];
    if (x !== undefined && y !== undefined) await pointAt(page, canvas, Number(x), Number(y));
    else if (direction === "window") whole = true;
    else if (direction === "layers") await showAllLayers(page);
    else throw new Error(`${shot.image}: “${direction}” is no direction`);
  }
  await settle(page);
  const path = new URL(`docs/images/${shot.image}`, root).pathname;
  await (whole ? page.screenshot({ path }) : canvas.screenshot({ path }));
  if (page.viewportSize()?.height === WINDOW.height) return;
  await page.setViewportSize(WINDOW);
  await settle(page);
  views.set(page, await mapping(page, canvas));
}

for (const { name, source, parent } of PAGES) {
  const parts = parent === "tutorial" ? lessonOf(readFileSync(new URL(source, root), "utf8")) : [];
  if (!parts.some((part) => part.kind === "shot")) continue;
  test(name, async ({ page }) => {
    test.setTimeout(120_000);
    await page.setViewportSize(WINDOW);
    const canvas = await openApp(page, { millimetres: true });
    for (const part of parts) {
      if (part.kind === "open") await open(page, part.file);
      if (part.kind === "shot") await take(page, canvas, part.shot);
      if (part.kind === "cad") for (const step of part.steps) await perform(page, canvas, step);
    }
    await expect(page.getByTestId("prompt")).toHaveText("Command:");
  });
}
