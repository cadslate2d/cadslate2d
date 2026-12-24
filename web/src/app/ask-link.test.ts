import { describe, expect, test } from "vitest";
import { ASK_LIMIT, askHash, askedIn } from "./ask-link";

describe("a link that puts a request in the AI's prompt", () => {
  test("carries the request as it was written", () => {
    const request = "A 120 × 80 mm plate, “square” corners & 4 holes, 10% off #1";
    expect(askedIn(askHash(request))).toBe(request);
  });

  test("carries one line of plain words, and not too long", () => {
    expect(askedIn(askHash("draw\n\ta\u0000 circle\u202e"))).toBe("draw a  circle");
    expect(askedIn(askHash("x".repeat(ASK_LIMIT)))).toBeDefined();
    expect(askedIn(askHash("x".repeat(ASK_LIMIT + 1)))).toBeUndefined();
    for (const hash of [
      "",
      "#",
      "#ask=",
      "#ask=%20",
      "#ask=%E0%A4%A",
      "#flange=1",
      "#ai-sign-in=x",
    ])
      expect(askedIn(hash), hash).toBeUndefined();
  });
});
