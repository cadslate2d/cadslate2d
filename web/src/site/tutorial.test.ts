// The tutorial (docs/tutorial/) kept true: each chapter's steps are done here,
// in its order, on a new drawing, and must be answered as the page says.
import { readFileSync, readdirSync } from "node:fs";
import { beforeAll, describe, expect, test } from "vitest";
import { PAGES } from "../../site-pages";
import { agrees, lessonOf, requestsOf, stepsOf, type Step } from "../../site/lesson";
import { askHash, askedIn } from "../app/ask-link";
import { CadEngine, KeyAction } from "../cad/engine";
import { loadEngineForTests } from "../cad/test-support";

beforeAll(loadEngineForTests);

const root = new URL("../../../", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, root), "utf8");

const chapters = PAGES.filter((page) => page.parent === "tutorial");
const pages = PAGES.filter((page) => page.slug.split("/")[0] === "tutorial");
/** Those that draw, each going on from where the one before ended. */
const lessons = chapters
  .map(({ name, source }) => ({
    name,
    runs: lessonOf(read(source)).flatMap((part) => (part.kind === "cad" ? [part.steps] : [])),
  }))
  .filter(({ runs }) => runs.length > 0);

/** Keys a step may name, beside Enter. */
const KEYS: Readonly<Record<string, KeyAction>> = {
  Escape: KeyAction.Escape,
  F8: KeyAction.ToggleOrtho,
};

/** What the program says when an answer is not taken. */
const REFUSAL =
  /is required\.$|^Unknown command|^Pick an object|^No object there|^Nothing to undo|^0 found/;

/** The drawing area on a laptop, with the panels open: a step must be in reach there. */
const WIDTH = 822;
const HEIGHT = 440;

/** A drawing as a person opening the app for the first time finds it. */
function reader() {
  const engine = new CadEngine();
  engine.resize(WIDTH, HEIGHT);
  let heard = 0;
  /** Where a place of the drawing is on the screen, read off two corners of the view. */
  const at = (x: number, y: number) => {
    const under = (sx: number, sy: number) => {
      engine.pointerMove(sx, sy, 0);
      const [wx = NaN, wy = NaN] = engine.uiState().cursor ?? [];
      return { wx, wy };
    };
    const a = under(2, 2);
    const b = under(WIDTH - 2, HEIGHT - 2);
    return [
      2 + ((x - a.wx) * (WIDTH - 4)) / (b.wx - a.wx),
      2 + ((y - a.wy) * (HEIGHT - 4)) / (b.wy - a.wy),
    ] as const;
  };
  return {
    engine,
    do(step: Step, where: string) {
      if (step.pointer) {
        const [x, y] = at(step.pointer.x, step.pointer.y);
        const inView = x > 0 && x < WIDTH && y > 0 && y < HEIGHT;
        expect(inView, `${where}: off the screen, at ${x}, ${y}`).toBe(true);
        engine.pointerMove(x, y, 0);
        if (step.pointer.does === "click") {
          engine.pointerDown(x, y, 0, 0);
          engine.pointerUp(x, y, 0, 0);
        }
      } else {
        const key = KEYS[step.typed ?? ""];
        if (key === undefined) engine.submitText(step.typed ?? "");
        else engine.key(key);
      }
      const log = engine.logSince(heard);
      heard += log.length;
      expect(
        log.filter((line) => REFUSAL.test(line)),
        where,
      ).toEqual([]);
      if (step.says === undefined) return;
      const { says } = step;
      const said = [engine.uiState().prompt, log.at(-1) ?? ""];
      expect(
        said.some((line) => agrees(says, line)),
        `${where}\n  the page: ${says}\n  the program: ${said.join("\n               ")}`,
      ).toBe(true);
    },
    /** What is drawn, whatever order and handles it was given. */
    drawn(): string[] {
      const lines = new TextDecoder().decode(engine.snapshotFile("dxf")).split(/\r?\n/);
      const records: string[] = [];
      for (let i = lines.indexOf("ENTITIES") + 1; lines[i + 1] !== "ENDSEC"; i += 2) {
        const code = Number(lines[i]);
        if (code === 0) records.push(String(lines[i + 1]));
        else if (code !== 5) records.push(`${records.pop() ?? ""} ${code}=${lines[i + 1] ?? ""}`);
      }
      return records.sort();
    },
  };
}

/** Does the runs of a chapter, and says what is drawn at the end. */
function follow(name: string, runs: readonly (readonly Step[])[]): string[] {
  const person = reader();
  for (const [at, steps] of runs.entries())
    for (const step of steps) person.do(step, `${name}, block ${at + 1}: ${step.shown}`);
  expect(person.engine.uiState().prompt, `${name}, at its end`).toBe("Command:");
  const drawn = person.drawn();
  person.engine.dispose();
  return drawn;
}

describe("the tutorial", () => {
  test("has every chapter that is written, and the start page leads to each", () => {
    const files = readdirSync(new URL("docs/tutorial/", root)).map((f) => `docs/tutorial/${f}`);
    expect(pages.map((page) => page.source).sort()).toEqual(files.sort());
    for (const { source } of chapters)
      expect(read("docs/tutorial/index.md")).toContain(`](${source.split("/").at(-1) ?? ""})`);
    expect(lessons.length).toBeGreaterThanOrEqual(3);
  });

  test("every step of every chapter is answered as the page says", () => {
    for (const { name, runs } of lessons) expect(follow(name, runs), name).not.toEqual([]);
  });

  test("a chapter's own start is where the one before it ends", () => {
    for (const [at, { name, runs }] of lessons.entries()) {
      const before = lessons[at - 1];
      if (before) expect(follow(name, runs.slice(0, 1))).toEqual(follow(before.name, before.runs));
    }
  });

  test("every command a page names is one the core knows", () => {
    const names = new Set(
      pages.flatMap(({ source }) =>
        [...read(source).matchAll(/`([A-Z]{2,})`/g)].map(([, name]) => name ?? ""),
      ),
    );
    expect(names.size).toBeGreaterThan(15);
    for (const name of names) {
      const engine = new CadEngine();
      engine.submitText(name);
      const unknown = engine.logSince(0).filter((line) => line.startsWith("Unknown command"));
      expect(unknown, name).toEqual([]);
      engine.dispose();
    }
  });

  test("every request it offers the AI is one the model is checked against, and fits its link", () => {
    const corpus = new Set(
      ["l1", "l2", "l3", "l4", "l5"].flatMap((level) =>
        read(`test-data/ai/${level}/cases.jsonl`)
          .split("\n")
          .filter((line) => line.trim())
          .map((line) => (JSON.parse(line) as { prompt: string }).prompt),
      ),
    );
    const offered = pages.flatMap(({ source }) =>
      lessonOf(read(source)).flatMap((part) => (part.kind === "ask" ? part.requests : [])),
    );
    expect(offered.length).toBeGreaterThanOrEqual(10);
    for (const request of offered) {
      expect(corpus, request).toContain(request);
      expect(askedIn(askHash(request)), request).toBe(request);
    }
  });
});

describe("a lesson's blocks", () => {
  test("a line is what to do, then what is said to it", () => {
    expect(stepsOf("LINE   Specify first point:\n\nEnter\nMTEXT two words\n")).toEqual([
      { shown: "LINE", typed: "LINE", says: "Specify first point:" },
      { shown: "Enter", typed: "" },
      { shown: "MTEXT two words", typed: "MTEXT two words" },
    ]);
    expect(stepsOf("click the edge (60,-0.5)  1 found, 1 total")).toEqual([
      {
        shown: "click the edge (60,-0.5)",
        pointer: { does: "click", x: 60, y: -0.5 },
        says: "1 found, 1 total",
      },
    ]);
  });

  test("what is said is matched whole, or up to its ellipsis", () => {
    expect(agrees("Command:", "Command:")).toBe(true);
    expect(agrees("Command:", "Command: LINE")).toBe(false);
    expect(agrees("Distance = 90 mm, …", "Distance = 90 mm, Delta X = 90 mm")).toBe(true);
    expect(agrees("Distance = 9 …", "Distance = 90 mm")).toBe(false);
  });

  test("pictures come in their place among the blocks, with what the pointer does", () => {
    const text =
      "```cad\nU\n```\n\n<!-- shot: hover 1,2; window -->\n![A](../images/tutorial-x-1.png)\n\n```ask\nA line\n```\n![B](../images/tutorial-x-2.png)\n";
    expect(lessonOf(text)).toEqual([
      { kind: "cad", steps: [{ shown: "U", typed: "U" }] },
      { kind: "shot", shot: { image: "tutorial-x-1.png", directions: ["hover 1,2", "window"] } },
      { kind: "ask", requests: ["A line"] },
      { kind: "shot", shot: { image: "tutorial-x-2.png", directions: [] } },
    ]);
    expect(requestsOf("a\n\nb\n")).toEqual(["a", "b"]);
  });
});
