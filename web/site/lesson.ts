/**
 * What a chapter of the tutorial asks its reader to do, read from its
 * Markdown. The page shows it (site-pages.ts), a test does it against the
 * engine (src/site/tutorial.test.ts), and the pictures are taken doing it
 * (shots/tutorial.shots.ts): one text, so none can say what the others do not.
 *
 * A fenced block tagged `cad` is a run of the command line, one answer to a
 * line, with what the program says after it, two spaces or more away:
 *
 *     CIRCLE                          Specify center point for circle …
 *     15,15                           Specify radius of circle or [Diameter]:
 *     Enter
 *     click the edge near (60,0)      1 found, 1 total
 *
 * `Enter` is the key alone; `click` and `move` are the pointer's, at the
 * place in brackets at the line's end. What is said may be cut short by `…`.
 *
 * A block tagged `ask` is requests for the AI, one to a line.
 *
 * A line that begins with a link to a drawing beside the chapter,
 * `[The plate](plate.dxf)`, has the reader open it: a chapter whose start
 * would take long to type has it ready.
 */

/** One line of a `cad` block. */
export interface Step {
  /** As the reader sees it. */
  readonly shown: string;
  /** What goes to the command line, `""` for Enter; absent when the pointer does it. */
  readonly typed?: string;
  readonly pointer?: { readonly does: "click" | "move"; readonly x: number; readonly y: number };
  /** The prompt, or the last line of the log, once it is done. */
  readonly says?: string;
}

const POINTER = /^(click|move)\b.*\((-?[\d.]+),(-?[\d.]+)\)$/;

const lines = (block: string) => block.split("\n").filter((line) => line.trim() !== "");

export function stepsOf(block: string): Step[] {
  return lines(block).map((line) => {
    const [, shown = "", said] = /^(\S.*?)(?: {2,}(\S.*))?$/.exec(line.trim()) ?? [];
    const says = said === undefined ? {} : { says: said };
    const pointer = POINTER.exec(shown);
    if (pointer) {
      const does = pointer[1] === "click" ? "click" : "move";
      return { shown, pointer: { does, x: Number(pointer[2]), y: Number(pointer[3]) }, ...says };
    }
    return { shown, typed: shown === "Enter" ? "" : shown, ...says };
  });
}

/** Whether `heard` is what a step said would be said. */
export function agrees(says: string, heard: string): boolean {
  return says.endsWith("…") ? heard.startsWith(says.slice(0, -1)) : heard === says;
}

export const requestsOf = (block: string): string[] => lines(block).map((line) => line.trim());

/** A picture and what the pointer does for it: `<!-- shot: hover 60,0 -->` on the line before. */
export interface Shot {
  readonly image: string;
  readonly directions: readonly string[];
}

export type LessonPart =
  | { readonly kind: "cad"; readonly steps: readonly Step[] }
  | { readonly kind: "ask"; readonly requests: readonly string[] }
  | { readonly kind: "shot"; readonly shot: Shot }
  /** The drawing's file name, in docs/tutorial/. */
  | { readonly kind: "open"; readonly file: string };

const PART =
  /^```(cad|ask)\n([\s\S]*?)^```$|^(?:<!-- shot: (.*?) -->\n)?!\[[^\]]*\]\(\S*?(tutorial-[\w-]+\.png)\)|^\[[^\]]*\]\(([\w-]+\.dxf)\)/gm;

/** A chapter's blocks and pictures, in the order it has them. */
export function lessonOf(markdown: string): LessonPart[] {
  return [...markdown.matchAll(PART)].map(([, tag, block = "", directions, image = "", file]) => {
    if (file !== undefined) return { kind: "open", file };
    if (tag === "cad") return { kind: "cad", steps: stepsOf(block) };
    if (tag === "ask") return { kind: "ask", requests: requestsOf(block) };
    return {
      kind: "shot",
      shot: { image, directions: directions?.split(";").map((d) => d.trim()) ?? [] },
    };
  });
}
