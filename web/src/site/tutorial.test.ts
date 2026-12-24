// The tutorial (docs/tutorial/) kept true: each chapter's steps are done here,
// in its order, on a new drawing, and must be answered as the page says.
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { beforeAll, describe, expect, test } from "vitest";
import { PAGES } from "../../site-pages";
import {
  agrees,
  lessonOf,
  requestsOf,
  stepsOf,
  type LessonPart,
  type Step,
} from "../../site/lesson";
import { askHash, askedIn } from "../app/ask-link";
import { CadEngine, KeyAction } from "../cad/engine";
import { loadEngineForTests } from "../cad/test-support";

beforeAll(loadEngineForTests);

const root = new URL("../../../", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, root), "utf8");

const chapters = PAGES.filter((page) => page.parent === "tutorial" && !page.aside);
const pages = PAGES.filter((page) => page.slug.split("/")[0] === "tutorial");
/** What of a chapter leaves the drawing other than it was. */
type Doing = Extract<LessonPart, { kind: "cad" | "open" }>;
/** Those that draw. */
const lessons = chapters
  .map(({ name, source }) => ({
    name,
    parts: lessonOf(read(source)).filter(
      (part): part is Doing => part.kind === "cad" || part.kind === "open",
    ),
  }))
  .filter(({ parts }) => parts.length > 0);

const drawingFile = (file: string) => new URL(`docs/tutorial/${file}`, root);
/** `UPDATE_SNAPSHOTS=1` writes the drawings again that chapters are started from. */
const UPDATE = process.env["UPDATE_SNAPSHOTS"] === "1";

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
      // A refusal is a mistake of the page's, unless it is what the page is showing.
      const told = step.says !== undefined && agrees(step.says, log.at(-1) ?? "");
      if (!told)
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
    open(file: string) {
      engine.loadDrawing(readFileSync(drawingFile(file)), file);
      const log = engine.logSince(heard);
      heard += log.length;
      expect(engine.uiState().documentName, `${file}\n${log.join("\n")}`).toBe(file);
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

/** Does the parts of a chapter, and says what is drawn at the end, as a list and as a file. */
function follow(name: string, parts: readonly Doing[]): { drawn: string[]; file: string } {
  const person = reader();
  for (const [at, part] of parts.entries())
    if (part.kind === "open") person.open(part.file);
    else for (const step of part.steps) person.do(step, `${name}, block ${at + 1}: ${step.shown}`);
  expect(person.engine.uiState().prompt, `${name}, at its end`).toBe("Command:");
  const file = new TextDecoder().decode(person.engine.snapshotFile("dxf"));
  const drawn = person.drawn();
  person.engine.dispose();
  return { drawn, file };
}

describe("the tutorial", () => {
  test("has every chapter that is written, and the start page leads to each", () => {
    const files = readdirSync(new URL("docs/tutorial/", root))
      .filter((file) => file.endsWith(".md"))
      .map((file) => `docs/tutorial/${file}`);
    expect(pages.map((page) => page.source).sort()).toEqual(files.sort());
    for (const { source } of pages.filter((page) => page.parent))
      expect(read("docs/tutorial/index.md")).toContain(`](${source.split("/").at(-1) ?? ""})`);
    expect(lessons.length).toBeGreaterThanOrEqual(9);
  });

  // Before the steps are done, for these are what some of them start from.
  test("a chapter's own start is where the one before it ends, or a new drawing", () => {
    const given = new Set<string>();
    for (const [at, { name, parts }] of lessons.entries()) {
      const before = lessons[at - 1];
      const [start] = parts;
      if (!before || !start) continue;
      if (start.kind === "open") {
        const { file } = follow(before.name, before.parts);
        if (UPDATE) writeFileSync(drawingFile(start.file), file);
        expect(existsSync(drawingFile(start.file)), `${name}: ${start.file}`).toBe(true);
        expect(readFileSync(drawingFile(start.file), "utf8"), `${name}: ${start.file}`).toBe(file);
        given.add(start.file);
      } else if (start.steps[0]?.typed !== "NEW")
        expect(follow(name, parts.slice(0, 1)).drawn).toEqual(
          follow(before.name, before.parts).drawn,
        );
    }
    const kept = readdirSync(new URL("docs/tutorial/", root)).filter((f) => f.endsWith(".dxf"));
    expect(kept.sort()).toEqual([...given].sort());
  });

  test("every step of every chapter is answered as the page says", () => {
    for (const { name, parts } of lessons) expect(follow(name, parts).drawn, name).not.toEqual([]);
  });

  test("every command a page names is one the core knows", () => {
    const names = new Set(
      [...chapters, ...pages.filter((page) => !page.parent)].flatMap(({ source }) =>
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

  test("a drawing to open is a link at the start of a line", () => {
    expect(lessonOf("[The plate](plate.dxf), as it was.\n\nSee [it](other.dxf).\n")).toEqual([
      { kind: "open", file: "plate.dxf" },
    ]);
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
