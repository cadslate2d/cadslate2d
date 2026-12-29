import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import type { AiAssistant, AiSnapshot } from "../app/ai-assistant";
import { elapsed, Problem } from "./AiPanel";

/** The panel's error box for a snapshot holding the given error. */
function problemOf(error: AiSnapshot["error"]): string {
  const snapshot = { error, busy: false } as unknown as AiSnapshot;
  return renderToStaticMarkup(
    createElement(Problem, { assistant: {} as AiAssistant, snapshot }),
  );
}

test("a refusal of a suspended account shows its message and no upgrade offer", () => {
  const html = problemOf({
    kind: "refused",
    message: "This account may not use the AI.",
  } as AiSnapshot["error"]);
  expect(html).toContain("This account may not use the AI.");
  expect(html).toContain('data-kind="refused"');
  expect(html).not.toContain("ai-upgrade");
  expect(html).not.toContain("Upgrade to Pro");
});

test("a plan refusal offers the upgrade", () => {
  const html = problemOf({
    kind: "plan",
    message: "This feature needs Pro.",
    needs: { plan: "pro", feature: "constraints" },
  } as AiSnapshot["error"]);
  expect(html).toContain("ai-upgrade");
  expect(html).toContain("Upgrade to Pro, monthly");
});

test("the time a request has been out reads in seconds, then minutes", () => {
  expect(elapsed(0)).toBe("0s");
  expect(elapsed(47.9)).toBe("47s");
  expect(elapsed(60)).toBe("1m 00s");
  expect(elapsed(65)).toBe("1m 05s");
  expect(elapsed(154.3)).toBe("2m 34s");
  expect(elapsed(-1)).toBe("0s");
});
