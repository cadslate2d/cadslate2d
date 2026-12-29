import { expect, test } from "vitest";
import { applicable, settled, type Limits } from "./NumberField";

const SECONDS: Limits = { min: 0.1 };
const PAGE: Limits = { min: 1, max: 12, whole: true };

test("only a number the limits allow as it stands is applied while typing (#582)", () => {
  // "0.5", key by key: the first two are on the way to it.
  expect(["0", "0.", "0.5"].map((text) => applicable(text, SECONDS))).toEqual([
    undefined,
    undefined,
    0.5,
  ]);
  expect(applicable("", SECONDS)).toBeUndefined();
  expect(applicable("3", SECONDS)).toBe(3);
  expect(applicable("0.50", SECONDS)).toBe(0.5);
  expect(["0", "5", "12", "13", "2.5", "-1"].map((text) => applicable(text, PAGE))).toEqual([
    undefined,
    5,
    12,
    undefined,
    undefined,
    undefined,
  ]);
});

test("the typing ended, a number beyond the limits is the nearest within them", () => {
  expect(settled("0", SECONDS)).toBe(0.1);
  expect(settled("0.25", SECONDS)).toBe(0.25);
  expect(settled("99999", SECONDS)).toBe(99999);
  expect(["0", "-3", "5", "2.6", "12.4", "40"].map((text) => settled(text, PAGE))).toEqual([
    1, 1, 5, 3, 12, 12,
  ]);
});

test("no number is nothing to take", () => {
  for (const text of ["", " ", "-", "1e", "Infinity", "NaN"]) {
    expect(settled(text, PAGE), text).toBeUndefined();
    expect(applicable(text, PAGE), text).toBeUndefined();
  }
});
