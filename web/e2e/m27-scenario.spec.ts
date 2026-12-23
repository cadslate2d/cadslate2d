// The M27 exit scenario: drawings from images (ADR-0042, #523–#530). A
// scanned plan is attached by hand, set to its written size with ALIGN, and
// traced over; a photo of a sketch goes with a request once the user agrees,
// its answer is previewed over it and accepted as one undo; and the drawing,
// both pictures in it, is saved as DXF, opened again, and plotted.
//
// The images are L7's: a sheet of the Historic American Buildings Survey
// and the sketch of a room. The request is answered by the tests' stand-in
// service (ai-fake.ts) with the corpus's recording of the real model.
import { readFileSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";
import { fakeAiService } from "./ai-fake";
import {
  chooseFile,
  downloadFrom,
  enter,
  entities,
  logLines,
  mapping,
  num,
  openApp,
  pixelsAround,
  polylines,
  prompt,
  rendererStats,
  type DxfRecord,
} from "./support";

const image = (name: string) =>
  readFileSync(new URL(`../../test-data/ai/l7/${name}`, import.meta.url));

/** L7's `room-en`. */
const REQUEST = "Draw this room from my sketch. The sizes are in metres.";
const ROOM = [
  [0, 0],
  [6000, 0],
  [6000, 2100],
  [3200, 2100],
  [3200, 4500],
  [0, 4500],
];

/** Where the scan is attached: clear of where the room is drawn. */
const LEFT = -60000;
/** The scan's height in pixels, and its plan's outline: each corner's pixel. */
const SCAN_HEIGHT = 1365;
const PLAN_PIXELS = [
  [893.5, 131.5],
  [893.5, 429.5],
  [1077.5, 429.5],
  [1077.5, 309.5],
  [1305.5, 309.5],
  [1305.5, 131.5],
] as const;
/** The same corners by the sizes the sheet writes, in millimetres. */
const PLAN = [
  [0, 6378.575],
  [0, 0],
  [3940.175, 0],
  [3940.175, 2565.4],
  [8816.975, 2565.4],
  [8816.975, 6378.575],
] as const;

const panel = (page: Page) => page.getByTestId("ai-panel");
const exported = async (page: Page) => (await downloadFrom(page, () => enter(page, "DXFOUT"))).text;

/** How many images and polylines the drawing holds. */
async function drawn(page: Page): Promise<number[]> {
  const text = await exported(page);
  return ["IMAGE", "LWPOLYLINE"].map((kind) => entities(text, kind).length);
}

/** Where an IMAGE shows its pixel `x`, `y`, counted from the top left as a picture's are. */
function shown(record: DxfRecord | undefined, x: number, y: number): [number, number] {
  const up = num(record, 23) - y;
  return [
    num(record, 10) + x * num(record, 11) + up * num(record, 12),
    num(record, 20) + x * num(record, 21) + up * num(record, 22),
  ];
}

const away = (a: readonly number[], b: readonly number[]) =>
  Math.hypot((a[0] ?? NaN) - (b[0] ?? NaN), (a[1] ?? NaN) - (b[1] ?? NaN));

/** Pixels of a picture's paper, faded or not, about a point of the drawing: far paler than the canvas. */
async function paper(page: Page, x: number, y: number): Promise<number> {
  const canvas = page.getByRole("region", { name: "Model space" }).locator("canvas");
  const at = (await mapping(page, canvas))(x, y);
  await page.mouse.move(5, 5);
  const box = await canvas.boundingBox();
  if (!box) throw new Error("no canvas");
  return pixelsAround(
    page,
    canvas,
    { x: at.x - box.x - box.width / 2, y: box.y + box.height / 2 - at.y },
    { width: 4, height: 4 },
    ([r, g, b]) => r > 60 && g > 60 && b > 60,
  );
}

/** How far apart two pictures are, drawn small: the mean difference of a sample, of 255. */
function difference(page: Page, a: string, b: string): Promise<number> {
  return page.evaluate(
    async ([one, other]) => {
      const samples = async (base64: string) => {
        const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
        const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/jpeg" }));
        const canvas = Object.assign(document.createElement("canvas"), { width: 128, height: 96 });
        const context = canvas.getContext("2d");
        if (!context) throw new Error("no 2D canvas");
        context.drawImage(bitmap, 0, 0, 128, 96);
        return context.getImageData(0, 0, 128, 96).data;
      };
      const [p, q] = [await samples(one), await samples(other)];
      return p.reduce((sum, value, i) => sum + Math.abs(value - (q[i] ?? 0)), 0) / p.length;
    },
    [a, b] as const,
  );
}

test("the M27 scenario: a scan traced, a sketch drawn by the AI, saved, opened, and plotted", async ({
  page,
  browser,
}) => {
  test.slow();
  const service = await fakeAiService(page);
  service.plan = "pro";
  const canvas = await openApp(page, { millimetres: true });
  await panel(page).getByLabel("Email").fill("scenario@example.com");
  await panel(page).getByRole("button", { name: "Email me a sign-in link" }).click();
  await page.goto("about:blank");
  await page.goto(`./?debug#ai-sign-in=${service.tokenFor("scenario@example.com")}`);
  await expect(canvas).toBeVisible();
  await expect.poll(async () => (await rendererStats(page)).frames).toBeGreaterThan(0);

  // 1. The scan, attached one unit a pixel, then set to the width it writes,
  // 28'-11 1/8", by the plan's two upper corners picked on it.
  await chooseFile(page, () => enter(page, "IMAGEATTACH"), {
    name: "telephone exchange.png",
    mimeType: "image/png",
    buffer: image("scan-telephone.png"),
  });
  await expect(prompt(page)).toHaveText("Specify insertion point:");
  await enter(page, `${LEFT},0`, "2048", "0");
  await expect(logLines(page).last()).toContainText("2048 × 1365 pixels");
  const scanned = ([x, y]: readonly [number, number]) => [LEFT + x, SCAN_HEIGHT - y] as const;
  const click = async ([x, y]: readonly [number, number]) => {
    const at = (await mapping(page, canvas))(x, y);
    await page.mouse.click(at.x, at.y);
  };
  await enter(page, "ZOOM", "W", `${LEFT + 850},900`, `${LEFT + 1350},1270`);
  await enter(page, "ALIGN", "ALL", "");
  await expect(prompt(page)).toHaveText("Specify first source point:");
  await click(scanned(PLAN_PIXELS[0]));
  await enter(page, `${LEFT + PLAN[0][0]},${PLAN[0][1]}`);
  await click(scanned(PLAN_PIXELS[5]));
  await enter(page, `${LEFT + PLAN[5][0]},${PLAN[5][1]}`, "Y");
  await expect(logLines(page).last()).toHaveText("1 object aligned.");

  // Traced over, each corner picked where the scan shows it.
  await enter(page, "ZOOM", "W", `${LEFT - 500},-500`, `${LEFT + 9300},6900`);
  expect(await paper(page, LEFT + 6000, 1000)).toBeGreaterThan(40);
  await enter(page, "PLINE");
  for (const [x, y] of PLAN) await click([LEFT + x, y]);
  await enter(page, "C");
  await expect(prompt(page)).toHaveText("Command:");
  let text = await exported(page);
  const [scan] = entities(text, "IMAGE");
  const [trace] = polylines(text);
  expect(trace?.closed).toBe(true);
  expect(trace?.vertices).toHaveLength(6);
  for (const [i, [x, y]] of PLAN.entries()) {
    const corner = [LEFT + x, y];
    // Within two pixels of the scan, 43 mm: of the sizes it writes, and of
    // where it shows the corner.
    expect(away(trace?.vertices[i] ?? [], corner)).toBeLessThan(43);
    expect(
      away(shown(scan, PLAN_PIXELS[i]?.[0] ?? NaN, PLAN_PIXELS[i]?.[1] ?? NaN), corner),
    ).toBeLessThan(43);
  }

  // 2. The sketch's photo with a request: shown and agreed to, then sent as
  // it is.
  await enter(page, "ZOOM", "W", "-2500,-1500", "8500,6000");
  await chooseFile(
    page,
    () => panel(page).getByRole("button", { name: "Attach picture…" }).click(),
    { name: "room.jpg", mimeType: "image/jpeg", buffer: image("sketch-room.jpg") },
  );
  await expect(panel(page).getByTestId("ai-attachment")).toContainText("2048 × 1536 pixels");
  await panel(page).getByLabel("What should be drawn or changed?").fill(REQUEST);
  await panel(page).getByRole("button", { name: "Ask" }).click();
  const consent = panel(page).getByTestId("ai-consent");
  await expect(consent).toContainText("not stored by the service");
  expect(service.interpreted).toHaveLength(0);
  await consent.getByRole("button", { name: "Send with the picture" }).click();
  const proposal = panel(page).getByTestId("ai-proposal");
  await expect(proposal).toContainText("Adds 2 objects");
  const sent = service.interpreted.at(-1)?.image;
  expect(sent).toMatchObject({ media_type: "image/jpeg", width: 2048, height: 1536 });
  expect(
    await difference(page, sent?.data ?? "", image("sketch-room.jpg").toString("base64")),
  ).toBeLessThan(3);

  // Previewed over its image, nothing yet in the drawing; accepted, one
  // step takes both away and one brings them back.
  await expect.poll(() => paper(page, 4500, 3300)).toBeGreaterThan(40);
  expect(await drawn(page)).toEqual([1, 1]);
  await proposal.getByRole("button", { name: "Accept" }).click();
  await expect(proposal).toHaveCount(0);
  await page.keyboard.press("Escape");
  expect(await drawn(page)).toEqual([2, 2]);
  await enter(page, "U");
  expect(await drawn(page)).toEqual([1, 1]);
  await expect.poll(() => paper(page, 4500, 3300)).toBe(0);
  await enter(page, "REDO");
  text = await exported(page);
  const room = polylines(text).find(({ vertices }) => vertices.every(([x]) => x > LEFT / 2));
  expect(room?.closed).toBe(true);
  expect(room?.vertices.map(([x, y]) => [x, y])).toEqual(ROOM);
  // The sketch lies under it: two corners it shows, within 5% of its width.
  const sketch = entities(text, "IMAGE").find((record) => num(record, 10) > LEFT / 2);
  const width = 2048 * Math.hypot(num(sketch, 11), num(sketch, 21));
  expect(away(shown(sketch, 396.6, 1242.7), [0, 0])).toBeLessThan(0.05 * width);
  expect(away(shown(sketch, 1805.9, 843.9), [6000, 2100])).toBeLessThan(0.05 * width);

  // 3. The file opened in another browser session, which holds nothing of
  // this one: both pictures come from the file, written again byte for byte.
  const other = await browser.newPage();
  await openApp(other);
  await chooseFile(other, () => enter(other, "OPEN"), {
    name: "from images.dxf",
    mimeType: "application/dxf",
    buffer: Buffer.from(text, "utf8"),
  });
  await expect(logLines(other).filter({ hasText: "2 images" })).not.toHaveCount(0);
  await enter(other, "ZOOM", "W", "-2500,-1500", "8500,6000");
  await expect.poll(() => paper(other, 4500, 3300)).toBeGreaterThan(40);
  await enter(other, "ZOOM", "W", `${LEFT - 500},-500`, `${LEFT + 9300},6900`);
  await expect.poll(() => paper(other, LEFT + 6000, 1000)).toBeGreaterThan(40);
  expect(await exported(other)).toBe(text);

  // Plotted, the page draws each picture once, as it is held: the scan's
  // PNG samples and the photo's JPEG.
  await enter(other, "PLOT");
  const pdf = await downloadFrom(other, () => enter(other, "A3", "E", "Fit", "Y", "C"));
  expect(pdf.text.match(/\/Subtype \/Image /g)).toHaveLength(2);
  expect(pdf.text).toMatch(
    /\/Width 2048 \/Height 1365 \/ColorSpace \/DeviceGray[^\n]*\/ASCII85Decode \/FlateDecode/,
  );
  expect(pdf.text).toMatch(
    /\/Width 2048 \/Height 1536 \/ColorSpace \/DeviceRGB[^\n]*\/ASCII85Decode \/DCTDecode/,
  );
  expect(pdf.text.match(/ cm\n\/Im\d+ Do\n/g)).toHaveLength(2);
  expect(pdf.text.endsWith("%%EOF\n")).toBe(true);
  await expect(prompt(other)).toHaveText("Command:");
  await expect(logLines(other).filter({ hasText: "Unknown command" })).toHaveCount(0);
  await other.close();
});
