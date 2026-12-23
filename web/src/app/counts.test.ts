import { describe, expect, test } from "vitest";
import { onRequestPost } from "../../../functions/count";
import { COUNTED_EVENTS } from "./counted-events";
import { asksNotToBeTracked, counter } from "./counts";

describe("the page's side", () => {
  test("an event is sent once per page load", () => {
    const sent: string[] = [];
    const count = counter(true, (event) => sent.push(event));
    count("app-visit");
    count("export");
    count("export");
    expect(sent).toEqual(["app-visit", "export"]);
  });

  test("a build that does not count sends nothing", () => {
    const sent: string[] = [];
    counter(false, (event) => sent.push(event))("app-visit");
    expect(sent).toEqual([]);
  });

  test("a browser that asks not to be tracked is heard", () => {
    expect(asksNotToBeTracked({ doNotTrack: null, globalPrivacyControl: true })).toBe(true);
    expect(asksNotToBeTracked({ doNotTrack: "1" })).toBe(true);
    expect(asksNotToBeTracked({ doNotTrack: null })).toBe(false);
  });
});

describe("the site's side (functions/count.ts)", () => {
  const post = (body: string, origin = "https://cadslate2d.com", bound = true) => {
    const points: unknown[] = [];
    const request = new Request("https://cadslate2d.com/count", {
      method: "POST",
      body,
      headers: { Origin: origin, "Content-Length": String(body.length), "User-Agent": "someone" },
    });
    const COUNTS = { writeDataPoint: (point: unknown) => void points.push(point) };
    return { points, answer: onRequestPost({ request, env: bound ? { COUNTS } : {} }) };
  };

  test.each(COUNTED_EVENTS)("%s is stored as its name, and nothing else", async (event) => {
    const { points, answer } = post(event);
    expect((await answer).status).toBe(204);
    expect(points).toEqual([{ indexes: [event], doubles: [1] }]);
  });

  test("anything else is refused and not stored", async () => {
    for (const [body, origin, status] of [
      ["LINE 0,0 100,50", undefined, 400],
      ["", undefined, 400],
      ["x".repeat(65), undefined, 413],
      ["export", "https://elsewhere.example", 403],
    ] as const) {
      const { points, answer } = post(body, origin);
      expect((await answer).status, body).toBe(status);
      expect(points).toEqual([]);
    }
  });

  test("with nowhere to store, it answers and stores nothing", async () => {
    expect((await post("export", undefined, false).answer).status).toBe(204);
  });
});
