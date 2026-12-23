// A round flange as what a machine cuts: the numbers, whether they make a
// part, and its circles. The pitch circle places the holes and is never one
// of them: FLANGE draws it as an ordinary circle, and a cut file must not.

export type Unit = "mm" | "in";

export interface Flange {
  readonly outer: number;
  readonly bore: number;
  /** The diameter of the circle the hole centres lie on. */
  readonly pitch: number;
  readonly count: number;
  readonly hole: number;
  readonly unit: Unit;
}

export interface Circle {
  readonly x: number;
  readonly y: number;
  readonly r: number;
}

export const DEFAULTS: Record<Unit, Flange> = {
  mm: { outer: 150, bore: 50, pitch: 110, count: 8, hole: 12, unit: "mm" },
  in: { outer: 6, bore: 2, pitch: 4.5, count: 8, hole: 0.5, unit: "in" },
};

/** The most holes FLANGE makes (`MAX_HOLES` in cad-document's generate.rs). */
const MAX_HOLES = 1000;
/** Finer than any machine cuts, and well above what `typed` rounds away. */
const MIN_SIZE = 0.001;
/** Far past any sheet, and well inside what the command line reads. */
const MAX_SIZE = 100_000;

/** Between the centres of two holes beside each other. */
const spacing = (f: Flange): number => f.pitch * Math.sin(Math.PI / f.count);

/** Why the numbers make no flange, or `undefined` when they do: FLANGE's own rules, held alike by a test, within the sizes a machine cuts. */
export function refusal(f: Flange): string | undefined {
  const sizes = [
    [f.outer, "outside diameter"],
    [f.bore, "bore"],
    [f.pitch, "bolt circle"],
    [f.hole, "hole diameter"],
  ] as const;
  for (const [value, name] of sizes) {
    if (!(value > 0)) return `Enter the ${name}: a number above zero.`;
    if (value < MIN_SIZE) return `The ${name} is too small.`;
    if (value > MAX_SIZE) return `The ${name} is too large.`;
  }
  if (!Number.isInteger(f.count) || f.count < 2 || f.count > MAX_HOLES)
    return `Enter the number of holes: a whole number from 2 to ${MAX_HOLES}.`;
  if (spacing(f) <= f.hole)
    return "The holes run into each other. Use fewer or smaller holes, or a larger bolt circle.";
  if (f.pitch + f.hole >= f.outer)
    return "The holes break the outside edge. Use a larger outside diameter or a smaller bolt circle.";
  if (f.bore + f.hole >= f.pitch)
    return "The holes break into the bore. Use a smaller bore or a larger bolt circle.";
  return undefined;
}

/** What is cut, inside first: the holes from 3 o'clock counter-clockwise, the bore, the outside. */
export function cuts(f: Flange): Circle[] {
  const holes = Array.from({ length: f.count }, (_, i) => {
    const angle = (2 * Math.PI * i) / f.count;
    return {
      x: (f.pitch / 2) * Math.cos(angle),
      y: (f.pitch / 2) * Math.sin(angle),
      r: f.hole / 2,
    };
  });
  return [...holes, { x: 0, y: 0, r: f.bore / 2 }, { x: 0, y: 0, r: f.outer / 2 }];
}

/** What a shop quotes from: the length of cut, the pierces, and the thinnest material left between two cuts. */
export function figures(f: Flange): { length: number; pierces: number; thinnest: number } {
  const circles = cuts(f);
  return {
    length: circles.reduce((sum, circle) => sum + 2 * Math.PI * circle.r, 0),
    pierces: circles.length,
    thinnest: Math.min(
      (f.outer - f.pitch - f.hole) / 2,
      (f.pitch - f.hole - f.bore) / 2,
      spacing(f) - f.hole,
    ),
  };
}

/** A command and its answers, as typed. */
export type Run = readonly [command: string, ...answers: string[]];

/** Never an exponent, which the command line does not read. */
const typed = (value: number): string => value.toFixed(9);

/** The flange as commands: the drawing's unit, then a CIRCLE for each cut. */
export function commands(f: Flange): Run[] {
  return [
    ["UNITS", f.unit.toUpperCase()],
    ...cuts(f).map(({ x, y, r }): Run => ["CIRCLE", `${typed(x)},${typed(y)}`, typed(r)]),
  ];
}

export const fileName = (f: Flange): string =>
  `flange-od${f.outer}-id${f.bore}-pcd${f.pitch}-${f.count}x${f.hole}-${f.unit}.dxf`;

// ── the link into the app ──

const IN_HASH = /^#flange=([^&]*)$/;

/** The fragment that opens the app with this flange drawn. A fragment stays in the browser. */
export const hashOf = (f: Flange): string =>
  `#flange=${[f.outer, f.bore, f.pitch, f.count, f.hole, f.unit].join(",")}`;

/** The flange a fragment asks for: none when it names none, or one that cannot be made. */
export function flangeIn(hash: string): Flange | undefined {
  const fields = IN_HASH.exec(hash)?.[1]?.split(",");
  const unit = fields?.[5];
  if (fields?.length !== 6 || (unit !== "mm" && unit !== "in")) return undefined;
  const [outer = NaN, bore = NaN, pitch = NaN, count = NaN, hole = NaN] = fields
    .slice(0, 5)
    .map(Number);
  const flange = { outer, bore, pitch, count, hole, unit } as const;
  return refusal(flange) === undefined ? flange : undefined;
}
