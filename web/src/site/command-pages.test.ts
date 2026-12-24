// The pages that say what the program has and has not — docs/features.md and
// docs/tutorial/autocad-users.md — held to the reference and to the engine: a
// command that is added, or one that was missed, makes them say so.
import { readFileSync } from "node:fs";
import { beforeAll, describe, expect, test } from "vitest";
import { commandAnchors } from "../../site-pages";
import { CadEngine } from "../cad/engine";
import { loadEngineForTests } from "../cad/test-support";

beforeAll(loadEngineForTests);

const read = (path: string) =>
  readFileSync(new URL(`../../../docs/${path}`, import.meta.url), "utf8");
const features = read("features.md");
const autocad = read("tutorial/autocad-users.md");

/** The commands, or aliases, a text names: capitals in code. */
const named = (markdown: string) =>
  new Set([...markdown.matchAll(/`(-?[A-Z][A-Z0-9]*|\d[A-Z]+)`/g)].map(([, name]) => name ?? ""));

/** Types `lines` into a new drawing in millimetres; what the log says last. */
function answer(...lines: string[]): string {
  const engine = new CadEngine();
  engine.resize(800, 600);
  for (const line of ["UNITS", "mm", ...lines]) engine.submitText(line);
  const last = engine.logSince(0).at(-1) ?? "";
  engine.dispose();
  return last;
}
const known = (name: string) => !answer(name).startsWith("Unknown command");

describe("the features page", () => {
  test("names every command of the reference, and none the program lacks", () => {
    const commands = new Set(commandAnchors(read("commands.md")).values());
    expect(commands.size).toBeGreaterThan(140);
    const listed = named(features);
    const missed = [...commands].filter((command) => !listed.has(command.toUpperCase()));
    expect(missed).toEqual([]);
    expect([...listed].filter((name) => !known(name))).toEqual([]);
  });
});

describe("the page for AutoCAD users", () => {
  const [before = "", rest = ""] = autocad.split("## What is not here");
  const [absent = "", after = ""] = rest.split("## What is new here");
  const [, habits = ""] = before.split("## Habits to change");
  const [same = ""] = before.split("## Habits to change");
  const rows = absent.split("\n").filter((line) => line.startsWith("| "));
  const column = (at: number) => rows.map((row) => row.split(" | ")[at] ?? "").join("\n");

  test("what it says is not here is not, and what it says to use is", () => {
    const missing = named(column(0));
    expect(missing.size).toBeGreaterThan(30);
    expect([...missing].filter(known)).toEqual([]);
    const here = new Set([...named(column(1)), ...named(same), ...named(after)]);
    expect(here.size).toBeGreaterThan(40);
    expect([...here].filter((name) => !known(name))).toEqual([]);
  });

  test("the habits it says to change do not work here, and what it says to do does", () => {
    const refused = /is required\.$/;
    for (const typed of ["END", "MID", "FROM", "'ZOOM", `1'6"`]) {
      expect(habits, typed).toContain(`\`${typed}\``);
      expect(answer("LINE", typed), typed).toMatch(refused);
    }
    for (const typed of ["18in", "1.5ft"]) {
      expect(habits, typed).toContain(`\`${typed}\``);
      expect(answer("LINE", "0,0", typed), typed).not.toMatch(refused);
    }
    // Enter at LINE's first prompt ends it, rather than going on from the last point.
    expect(answer("LINE", "0,0", "10,0", "", "LINE", "", "20,20")).toMatch(/^Unknown command/);
  });

  test("its lines for ALIASEDIT are taken as acad.pgp has them", () => {
    const [, lines = ""] = /```text\n([\s\S]*?)```/.exec(autocad) ?? [];
    expect(lines.trim().split("\n")).toHaveLength(2);
    for (const alias of ["MO", "PR"]) {
      expect(known(alias), alias).toBe(false);
      const engine = new CadEngine();
      engine.restoreSettings(0, "mm", lines);
      engine.submitText(alias);
      expect(engine.uiState().prompt, alias).toMatch(/^Select objects/);
      engine.dispose();
    }
  });
});
