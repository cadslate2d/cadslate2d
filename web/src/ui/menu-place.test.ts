import { describe, expect, it } from "vitest";
import { submenuCorner } from "./menu-place";

const view = { width: 1280, height: 720 };
const item = (left: number, top: number) => ({ left, top, width: 220, height: 22 });
/** The submenu where the styles put it: at the item's right, its first entry level with it. */
const beside = (
  at: { left: number; top: number; width: number },
  width: number,
  height: number,
) => ({
  left: at.left + at.width,
  top: at.top - 5,
  width,
  height,
});

describe("where a submenu opens", () => {
  it("is at the right of its item when there is room, to the last pixel", () => {
    const roomy = item(100, 200);
    expect(submenuCorner(beside(roomy, 240, 100), roomy, view)).toEqual({ left: 320, top: 195 });
    const exact = item(820, 625);
    expect(submenuCorner(beside(exact, 240, 100), exact, view)).toEqual({ left: 1040, top: 620 });
  });

  it("is at the left of its item when the right has no room (#587)", () => {
    const at = item(1060, 200);
    expect(submenuCorner(beside(at, 240, 100), at, view)).toEqual({ left: 820, top: 195 });
  });

  it("moves up when it would pass the bottom", () => {
    const at = item(100, 690);
    expect(submenuCorner(beside(at, 240, 100), at, view)).toEqual({ left: 320, top: 620 });
  });

  it("is against the window's edge when neither side has room", () => {
    const at = item(100, 200);
    const narrow = { width: 400, height: 720 };
    expect(submenuCorner(beside(at, 240, 100), at, narrow)).toEqual({ left: 160, top: 195 });
  });

  it("keeps its first entries in view when it is larger than the window", () => {
    const at = item(10, 50);
    const tiny = { width: 200, height: 80 };
    expect(submenuCorner(beside(at, 240, 100), at, tiny)).toEqual({ left: 0, top: 0 });
  });
});
