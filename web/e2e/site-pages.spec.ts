// What a reader without a canvas gets (site-pages.ts): the page's own text
// before any script, the static pages beside the app, and what tells search
// engines where they are.
import { readFile } from "node:fs/promises";
import { expect, test } from "@playwright/test";

/** The address `pnpm build:e2e` builds the site for. */
const SITE = "https://site.e2e.invalid/";
const CHAPTERS = [
  "first-drawing/",
  "precision/",
  "editing/",
  "layers/",
  "annotation/",
  "plotting/",
  "files/",
  "blocks/",
  "constraints/",
  "ai/",
].map((chapter) => `tutorial/${chapter}`);
const TOP = [
  "tutorial/",
  "features/",
  "dwg-editor/",
  "commands/",
  "ai-assistant/",
  "flange-dxf-generator/",
];
/** In the sitemap's order. */
const PAGES = ["tutorial/", ...CHAPTERS, "tutorial/autocad-users/", ...TOP.slice(1)];

test("the page says what the program is before any script runs", async ({ browser }) => {
  const context = await browser.newContext({ javaScriptEnabled: false });
  const page = await context.newPage();
  await page.goto("./");
  await expect(page).toHaveTitle("CadSlate2D — Free Online 2D CAD, DXF and DWG Editor");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("CadSlate2D");
  await expect(page.getByText("free online 2D CAD program")).toBeVisible();
  for (const path of TOP) await expect(page.locator(`a[href="${path}"]`)).toBeVisible();
  await context.close();
});

test("the app takes the text's place and keeps the title", async ({ page }) => {
  await page.goto("./");
  await expect(page.locator("header")).toHaveAttribute("data-core-version", /.+/);
  await expect(page.locator(".intro")).toHaveCount(0);
  await expect(page).toHaveTitle("CadSlate2D — Free Online 2D CAD, DXF and DWG Editor");
});

test("without WebGL2 the drawing area leads to the pages", async ({ page }) => {
  await page.addInitScript(() => {
    HTMLCanvasElement.prototype.getContext = () => null;
  });
  await page.goto("./");
  await expect(page.getByRole("alert")).toContainText("WebGL2 is not available");
  await page.getByRole("link", { name: "every command" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Command reference");
});

for (const path of PAGES) {
  test(`${path} is a whole page whose links and pictures are there`, async ({ page, request }) => {
    const problems: string[] = [];
    page.on("console", (message) => {
      if (message.type() === "error") problems.push(message.text());
    });
    await page.goto(`./${path}`);
    await expect(page.getByRole("heading", { level: 1 })).toHaveCount(1);
    await expect(page.locator('meta[name="description"]')).toHaveAttribute("content", /.{50,}/);
    await expect(page.locator('link[rel="canonical"]')).toHaveAttribute("href", SITE + path);

    // Every picture drew, and every link within the site leads somewhere.
    const widths = await page
      .locator("img")
      .evaluateAll((images) => images.map((image) => (image as HTMLImageElement).naturalWidth));
    for (const width of widths) expect(width).toBeGreaterThan(0);
    const links = await page
      .locator("a")
      .evaluateAll((anchors) => anchors.map((anchor) => (anchor as HTMLAnchorElement).href));
    const origin = new URL(page.url()).origin;
    const within = new Set(links.filter((link) => new URL(link).origin === origin));
    expect(within.size).toBeGreaterThanOrEqual(TOP.length + 1);
    for (const link of within) {
      const answer = await request.get(link);
      expect(answer.status(), link).toBe(200);
      // A link to a part of a page: the part is there. The app's fragments are not parts.
      const { hash, pathname } = new URL(link);
      if (hash && pathname !== "/") expect(await answer.text()).toContain(`id="${hash.slice(1)}"`);
    }
    // Everything else is on GitHub: no document's relative link was left as it was.
    for (const link of links.filter((link) => !within.has(link)))
      expect(link).toMatch(/^https:\/\//);
    expect(problems).toEqual([]);

    // Narrow, as on a phone: the page itself never scrolls sideways.
    await page.setViewportSize({ width: 390, height: 800 });
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth),
    ).toBeLessThanOrEqual(0);

    await page
      .getByRole("navigation", { name: "Site" })
      .getByRole("link", { name: "Open the editor" })
      .click();
    await expect(page.locator("header")).toHaveAttribute("data-core-version", /.+/);
  });
}

test("the tutorial is read from its start page to its last chapter, and back", async ({ page }) => {
  await page.goto("./tutorial/");
  await page.getByRole("main").getByRole("link", { name: "Your first drawing" }).click();
  for (const [at, chapter] of CHAPTERS.entries()) {
    await expect(page).toHaveURL(new RegExp(`/${chapter}$`));
    await expect(page.getByRole("navigation", { name: "Breadcrumb" })).toHaveText(
      `Tutorial › Chapter ${at + 1} of ${CHAPTERS.length}`,
    );
    const next = page.getByRole("navigation", { name: "Previous and next" }).locator("[rel=next]");
    if (at < CHAPTERS.length - 1) await next.click();
    else await expect(next).toHaveCount(0);
  }
  await page
    .getByRole("navigation", { name: "Breadcrumb" })
    .getByRole("link", { name: "Tutorial" })
    .click();
  await expect(page).toHaveURL(/\/tutorial\/$/);
});

test("a chapter shows what to type beside what is said to it, and opens the editor beside itself", async ({
  page,
}) => {
  await page.goto("./tutorial/first-drawing/");
  const row = page.getByRole("row", { name: "RECTANG" });
  await expect(row.getByRole("cell")).toHaveText("Specify first corner point:");
  const opened = page.waitForEvent("popup");
  await page.getByRole("main").getByRole("link", { name: "Open the editor" }).click();
  await expect((await opened).locator("header")).toHaveAttribute("data-core-version", /.+/);
  await expect(page).toHaveURL(/first-drawing/);
});

test("a chapter gives its reader the drawing it starts from", async ({ page }) => {
  await page.goto("./tutorial/layers/");
  const saved = page.waitForEvent("download");
  await page.getByRole("link", { name: "plate.dxf" }).click();
  const drawing = await saved;
  expect(drawing.suggestedFilename()).toBe("plate.dxf");
  expect(await readFile(await drawing.path(), "utf8")).toContain("LWPOLYLINE");
});

test("the page for AutoCAD users is beside the chapters, and a command leads to its entry", async ({
  page,
}) => {
  await page.goto("./tutorial/");
  await page.getByRole("main").getByRole("link", { name: "For AutoCAD users" }).click();
  await expect(page).toHaveURL(/\/tutorial\/autocad-users\/$/);
  await expect(page.getByRole("navigation", { name: "Breadcrumb" })).toHaveText(
    "Tutorial › For AutoCAD users",
  );
  await expect(page.getByRole("navigation", { name: "Previous and next" })).toHaveCount(0);
  // An alias leads where its command does: the command's own row, not a mention of it before.
  await page.getByRole("link", { name: "LA", exact: true }).click();
  await expect(page).toHaveURL(/\/commands\/#layer$/);
  const row = page.getByRole("row").filter({ has: page.locator("#layer") });
  await expect(row).toBeInViewport();
  await expect(row.getByRole("cell").first()).toHaveText("LAYER");

  await page
    .getByRole("navigation", { name: "Site" })
    .getByRole("link", { name: "Features" })
    .click();
  await page.getByRole("link", { name: "FLOORPLAN", exact: true }).click();
  await expect(page.locator("#floorplan")).toBeInViewport();
});

test("robots.txt, the sitemap, and the canonical links agree on the site", async ({
  page,
  request,
}) => {
  expect(await (await request.get("./robots.txt")).text()).toContain(`Sitemap: ${SITE}sitemap.xml`);
  const sitemap = await (await request.get("./sitemap.xml")).text();
  const addresses = [...sitemap.matchAll(/<loc>(.*?)<\/loc>/g)].map((match) => match[1]);
  expect(addresses).toEqual(["", ...PAGES].map((path) => SITE + path));

  await page.goto("./");
  await expect(page.locator('link[rel="canonical"]')).toHaveAttribute("href", SITE);
  const image = await page.locator('meta[property="og:image"]').getAttribute("content");
  expect(image?.startsWith(SITE)).toBe(true);
  expect((await request.get(`./${image?.slice(SITE.length)}`)).status()).toBe(200);

  const missing = await (await request.get("./404.html")).text();
  expect(missing).toContain("Page not found");
  expect(missing).toContain('content="noindex"');
});
