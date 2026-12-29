import { afterEach, expect, test } from "vitest";
import { keptByBrowser, keptByTab, type KeptText } from "./browser-storage";

const both: ["localStorage" | "sessionStorage", KeptText][] = [
  ["localStorage", keptByBrowser],
  ["sessionStorage", keptByTab],
];

const originals = both.map(
  ([name]) => [name, Object.getOwnPropertyDescriptor(globalThis, name)] as const,
);
afterEach(() => {
  for (const [name, original] of originals) {
    if (original) Object.defineProperty(globalThis, name, original);
    else Reflect.deleteProperty(globalThis, name);
  }
});

function install(name: string, get: () => unknown): void {
  Object.defineProperty(globalThis, name, { configurable: true, get });
}

test.each(both)("%s keeps text, and forgets it", (name, kept) => {
  const values = new Map<string, string>();
  install(name, () => ({
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => values.set(key, value),
    removeItem: (key: string) => values.delete(key),
  }));
  expect(kept.read("a")).toBeNull();
  kept.write("a", "");
  expect(kept.read("a")).toBe("");
  kept.write("a", "one");
  expect(kept.read("a")).toBe("one");
  kept.write("a", null);
  expect(values.has("a")).toBe(false);
});

test.each(both)("%s blocked is nothing kept, and no error (#581)", (name, kept) => {
  install(name, () => {
    throw new DOMException("Access is denied for this document.", "SecurityError");
  });
  kept.write("a", "one");
  kept.write("a", null);
  expect(kept.read("a")).toBeNull();
});

test.each(both)("%s that is full keeps what it had", (name, kept) => {
  install(name, () => ({
    getItem: () => "before",
    setItem: () => {
      throw new DOMException("The quota has been exceeded.", "QuotaExceededError");
    },
  }));
  kept.write("a", "after");
  expect(kept.read("a")).toBe("before");
});
