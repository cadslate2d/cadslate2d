// The flange page (web/flange-dxf-generator/): five numbers, a picture of
// what is cut, and its DXF. The page's words are in its HTML, where a
// search engine reads them without running this.
import "../ui/theme.css";
import "../../site/page.css";
import "./flange.css";
import { COUNTS_EVENTS, countEvent } from "../app/counts";
import { DEFAULTS, cuts, figures, hashOf, refusal, type Flange, type Unit } from "./flange";

const NUMBERS = ["outer", "bore", "pitch", "count", "hole"] as const;
const SVG = "http://www.w3.org/2000/svg";

function byId<T extends Element>(id: string): T {
  const element = document.getElementById(id);
  if (!element) throw new Error(`missing #${id}`);
  return element as unknown as T;
}

const form = byId<HTMLFormElement>("flange-form");
const download = byId<HTMLButtonElement>("download");
const openApp = byId<HTMLAnchorElement>("open-app");
const message = byId<HTMLParagraphElement>("message");
const preview = byId<SVGSVGElement>("preview");
const caption = byId<HTMLElement>("figures");
const input = (name: (typeof NUMBERS)[number]) => byId<HTMLInputElement>(name);

function read(): Flange {
  const unit = new FormData(form).get("unit") === "in" ? "in" : "mm";
  const [outer = 0, bore = 0, pitch = 0, count = 0, hole = 0] = NUMBERS.map(
    (name) =>
      // NaN for an empty field, which is then asked for.
      input(name).valueAsNumber,
  );
  return { outer, bore, pitch, count, hole, unit };
}

const shown = (value: number, digits: number): string => String(Number(value.toFixed(digits)));

function circle(name: string, x: number, y: number, r: number): SVGElement {
  const element = document.createElementNS(SVG, "circle");
  element.setAttribute("class", name);
  // The drawing's y points up, the page's down.
  for (const [key, value] of Object.entries({ cx: x, cy: -y, r }))
    element.setAttribute(key, String(value));
  return element;
}

function draw(f: Flange): void {
  const half = f.outer * 0.54;
  preview.setAttribute("viewBox", `${-half} ${-half} ${2 * half} ${2 * half}`);
  const circles = cuts(f);
  preview.replaceChildren(
    ...circles
      .map(({ x, y, r }, i) => circle(i === circles.length - 1 ? "plate" : "cut", x, y, r))
      .reverse(),
    circle("reference", 0, 0, f.pitch / 2),
  );
  const { length, pierces, thinnest } = figures(f);
  const digits = f.unit === "mm" ? 1 : 3;
  caption.textContent =
    `Cut length ${shown(length, digits)} ${f.unit}, ${pierces} pierces. ` +
    `Thinnest material between cuts: ${shown(thinnest, digits)} ${f.unit}. ` +
    "The dashed bolt circle is for reference and is not in the file.";
}

/** Shows the form's flange, or why there is none, the last one drawn left faded. */
function refresh(): void {
  const flange = read();
  const refused = refusal(flange);
  message.textContent = refused ?? "";
  download.disabled = refused !== undefined;
  preview.classList.toggle("stale", refused !== undefined);
  openApp.toggleAttribute("hidden", refused !== undefined);
  if (refused !== undefined) {
    caption.textContent = "";
    return;
  }
  openApp.href = `../${hashOf(flange)}`;
  draw(flange);
}

/** The other unit's example, unless the numbers are the user's: those are kept as typed. */
function changeUnit(unit: Unit): void {
  const other = DEFAULTS[unit === "mm" ? "in" : "mm"];
  if (!NUMBERS.every((name) => input(name).valueAsNumber === other[name])) return;
  for (const name of NUMBERS) input(name).value = String(DEFAULTS[unit][name]);
}

form.addEventListener("input", (event) => {
  if (event.target instanceof HTMLInputElement && event.target.name === "unit")
    changeUnit(read().unit);
  refresh();
});

form.addEventListener("submit", (event) => {
  event.preventDefault();
  const flange = read();
  if (refusal(flange) !== undefined) return;
  download.disabled = true;
  message.textContent = "Making the file…";
  void import("./flange-file")
    .then(({ downloadFlange }) => downloadFlange(flange))
    .then(
      () => {
        countEvent("flange-download");
        refresh();
        message.textContent ||= "The file is in your downloads.";
      },
      (error: unknown) => {
        console.error(error);
        refresh();
        message.textContent = "The file could not be made. Reload the page and try again.";
      },
    );
});

openApp.addEventListener("click", () => countEvent("flange-open-app"));

if (COUNTS_EVENTS)
  byId<HTMLElement>("privacy").textContent +=
    " This site counts visits and downloads, with nothing that identifies you.";
refresh();
// Come back to, the page has its fields filled in again after this has run,
// and no field says so.
window.addEventListener("pageshow", refresh);
countEvent("flange-visit");
