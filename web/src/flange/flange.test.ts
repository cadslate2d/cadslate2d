import { beforeAll, describe, expect, test } from "vitest";
import { CadEngine } from "../cad/engine";
import { loadEngineForTests } from "../cad/test-support";
import {
  cuts,
  DEFAULTS,
  figures,
  fileName,
  flangeIn,
  hashOf,
  refusal,
  type Flange,
} from "./flange";
import { flangeDxf } from "./flange-file";

beforeAll(loadEngineForTests);

/** The circles of a DXF's entities, `x y r`, and the types of everything there. */
function entitiesOf(dxf: string) {
  const lines = dxf.split(/\r?\n/).map((line) => line.trim());
  const pairs: [string, string][] = [];
  for (let i = 0; i + 1 < lines.length; i += 2) pairs.push([lines[i] ?? "", lines[i + 1] ?? ""]);
  const from = pairs.findIndex(([code, value]) => code === "2" && value === "ENTITIES");
  const section = pairs.slice(from + 1);
  const entities: Record<string, string>[] = [];
  for (const [code, value] of section.slice(
    0,
    section.findIndex(([code, value]) => code === "0" && value === "ENDSEC"),
  )) {
    if (code === "0") entities.push({ type: value });
    else Object.assign(entities.at(-1) ?? {}, { [code]: value });
  }
  return entities;
}

describe("the DXF", () => {
  test.each([DEFAULTS.mm, DEFAULTS.in, { ...DEFAULTS.mm, outer: 200.5, count: 7, hole: 0.25 }])(
    "holds the cuts and nothing else: $outer $unit",
    (flange) => {
      const dxf = new TextDecoder().decode(flangeDxf(flange));
      const entities = entitiesOf(dxf);
      expect(new Set(entities.map((e) => e.type))).toEqual(new Set(["CIRCLE"]));
      expect(new Set(entities.map((e) => e["8"]))).toEqual(new Set(["0"]));
      expect(entities).toHaveLength(flange.count + 2);
      cuts(flange).forEach((cut, i) => {
        expect(Number(entities[i]?.["10"])).toBeCloseTo(cut.x, 8);
        expect(Number(entities[i]?.["20"])).toBeCloseTo(cut.y, 8);
        expect(Number(entities[i]?.["40"])).toBeCloseTo(cut.r, 8);
      });
      // A pitch circle in the file would be cut, and the part with it.
      expect(entities.some((e) => Number(e["40"]) === flange.pitch / 2)).toBe(false);
      expect(dxf).toMatch(new RegExp(`\\$INSUNITS\\s+70\\s+${flange.unit === "mm" ? 4 : 1}\\s`));
    },
  );
});

// One rule, said twice: the page's words are its own, what it refuses is FLANGE's.
test("the page refuses what FLANGE refuses", () => {
  const engineMakes = (f: Flange): boolean => {
    const engine = new CadEngine();
    engine.invoke("FLANGE");
    for (const answer of ["Round", "0,0", f.outer, f.bore, f.pitch, f.count, f.hole])
      engine.submitText(String(answer));
    const makes = engine.uiState().canUndo;
    engine.dispose();
    return makes;
  };
  let made = 0;
  let refused = 0;
  for (const outer of [100, 121, 122, 123, 150])
    for (const bore of [50, 97, 98, 99])
      for (const pitch of [60, 110])
        for (const count of [2, 8, 28, 29])
          for (const hole of [12, 12.5]) {
            const flange = { outer, bore, pitch, count, hole, unit: "mm" } as const;
            const makes = engineMakes(flange);
            expect(refusal(flange) === undefined, JSON.stringify(flange)).toBe(makes);
            if (makes) made += 1;
            else refused += 1;
          }
  expect(made).toBeGreaterThan(10);
  expect(refused).toBeGreaterThan(10);
});

test("a missing or impossible number is asked for by name", () => {
  const f = DEFAULTS.mm;
  expect(refusal({ ...f, bore: NaN })).toContain("bore");
  expect(refusal({ ...f, outer: 0 })).toContain("outside diameter");
  expect(refusal({ ...f, hole: -1 })).toContain("hole diameter");
  expect(refusal({ ...f, count: 2.5 })).toContain("number of holes");
  expect(refusal({ ...f, count: 1 })).toContain("number of holes");
  expect(refusal({ ...f, outer: Infinity })).toContain("too large");
  expect(refusal({ ...f, hole: 5e-10 })).toContain("too small");
});

test("a cut the engine refuses gives no file, rather than one without it", () => {
  expect(() => flangeDxf({ ...DEFAULTS.mm, hole: 5e-10 })).toThrow("CIRCLE refused");
});

test("the figures a shop quotes from", () => {
  const { length, pierces, thinnest } = figures(DEFAULTS.mm);
  // π · (150 + 50 + 8 · 12)
  expect(length).toBeCloseTo(929.911, 3);
  expect(pierces).toBe(10);
  // (150 − 110 − 12) / 2
  expect(thinnest).toBe(14);
});

test("the link into the app carries the flange, and only one that can be made", () => {
  for (const flange of Object.values(DEFAULTS)) expect(flangeIn(hashOf(flange))).toEqual(flange);
  for (const hash of [
    "",
    "#",
    "#ai-sign-in=abc",
    "#flange=",
    "#flange=150,50,110,8,12",
    "#flange=150,50,110,8,12,cm",
    "#flange=150,50,110,8,12,mm,1",
    "#flange=100,50,110,8,12,mm",
    "#flange=OPEN,50,110,8,12,mm",
    "#flange=1e999,50,110,8,12,mm",
  ])
    expect(flangeIn(hash), hash).toBeUndefined();
});

test("the file is named by its sizes", () => {
  expect(fileName(DEFAULTS.in)).toBe("flange-od6-id2-pcd4.5-8x0.5-in.dxf");
});
