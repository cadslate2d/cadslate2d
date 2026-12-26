import { expect, test, vi } from "vitest";
import {
  RELOAD_WAIT_MS,
  SlotAutosave,
  webLockClaims,
  type SlotClaims,
  type SlotStorage,
} from "./autosave";
import type { AutosaveRecord } from "./host-services";

/** A browser: its storage, and who holds each slot. */
class FakeBrowser implements SlotStorage {
  readonly records = new Map<string, AutosaveRecord>();
  readonly holders = new Map<string, FakeTab>();
  /** Whether it has Web Locks. */
  locks = true;
  /** The slots it fails to read, and to delete. */
  readonly unreadable = new Set<string>();
  readonly undeletable = new Set<string>();

  keys = () => Promise.resolve([...this.records.keys()]);
  get = (key: string) =>
    this.unreadable.has(key)
      ? Promise.reject(new Error("cannot read"))
      : Promise.resolve(this.records.get(key));
  put = (key: string, record: AutosaveRecord) => {
    this.records.set(key, record);
    return Promise.resolve();
  };
  delete = (key: string) => {
    if (this.undeletable.has(key)) return Promise.reject(new Error("cannot delete"));
    this.records.delete(key);
    return Promise.resolve();
  };

  /** The slot that holds the drawing of this name. */
  slotOf = (name: string) =>
    [...this.records].find(([, record]) => record.name === name)?.[0] ?? "none";
  names = () => [...this.records.values()].map((record) => record.name).sort();
}

/** One tab of it. */
class FakeTab implements SlotClaims {
  readonly #browser: FakeBrowser;
  #slots: string[];
  readonly #answered = new Map<string, number>();
  waits: number[] = [];

  constructor(browser: FakeBrowser, slots: string[] = []) {
    this.#browser = browser;
    this.#slots = slots;
  }

  get exclusive() {
    return this.#browser.locks;
  }

  claim(slot: string, waitMs: number): Promise<(() => void) | undefined> {
    this.waits.push(waitMs);
    const { holders } = this.#browser;
    if (!this.exclusive) return Promise.resolve(() => undefined);
    if (holders.has(slot)) return Promise.resolve(undefined);
    holders.set(slot, this);
    return Promise.resolve(() => void holders.delete(slot));
  }
  remembered = () => this.#slots;
  remember = (slots: string[]) => {
    this.#slots = slots;
  };
  answered = (slot: string, savedAt: number) => this.#answered.get(slot) === savedAt;
  answer = (slot: string, savedAt: number) => void this.#answered.set(slot, savedAt);

  /** The tab closes, crashes, or its page goes for another. */
  die(): void {
    const { holders } = this.#browser;
    for (const [slot, tab] of [...holders]) if (tab === this) holders.delete(slot);
  }
}

let now = 0;
const drawing = (name: string, exported = false): AutosaveRecord => ({
  name,
  bytes: new Uint8Array(),
  savedAt: (now += 1),
  exported,
});

function open(browser: FakeBrowser, slots?: string[]) {
  const tab = new FakeTab(browser, slots);
  return { tab, autosave: new SlotAutosave(browser, tab) };
}

test("a drawing in an open tab is neither offered to another nor written over by it", async () => {
  const browser = new FakeBrowser();
  const a = open(browser);
  await a.autosave.save(drawing("a"));
  const b = open(browser);
  expect(await b.autosave.load()).toBeUndefined();
  await b.autosave.discard();
  await b.autosave.save(drawing("b"));
  await b.autosave.clear();
  expect(browser.names()).toEqual(["a"]);

  // A crashes, and is opened again.
  a.tab.die();
  expect((await open(browser).autosave.load())?.name).toBe("a");
});

test("what tabs left behind is offered newest first, each to one tab", async () => {
  const browser = new FakeBrowser();
  for (const name of ["older", "newer"]) {
    const { tab, autosave } = open(browser);
    await autosave.save(drawing(name));
    tab.die();
  }
  const [a, b] = [open(browser), open(browser)];
  expect((await a.autosave.load())?.name).toBe("newer");
  expect((await b.autosave.load())?.name).toBe("older");
  // Asked again before the answer — an app started twice — it is the same.
  expect((await a.autosave.load())?.name).toBe("newer");
});

test("a drawing a file holds is not offered, and goes", async () => {
  const browser = new FakeBrowser();
  const { tab, autosave } = open(browser);
  await autosave.save(drawing("saved", true));
  tab.die();
  expect(await open(browser).autosave.load()).toBeUndefined();
  expect(browser.names()).toEqual([]);
});

test("discarding forgets what was offered, not what this tab keeps (#577)", async () => {
  const browser = new FakeBrowser();
  const old = open(browser);
  await old.autosave.save(drawing("old"));
  old.tab.die();
  const { tab, autosave } = open(browser);
  await autosave.load();
  await autosave.save(drawing("meanwhile"));
  expect(browser.names()).toEqual(["meanwhile", "old"]);
  await autosave.discard();
  expect(browser.names()).toEqual(["meanwhile"]);
  tab.die();
  expect((await open(browser).autosave.load())?.name).toBe("meanwhile");
});

test("an adopted drawing takes the place of what this tab kept", async () => {
  const browser = new FakeBrowser();
  const old = open(browser);
  await old.autosave.save(drawing("old"));
  old.tab.die();
  const { autosave } = open(browser);
  await autosave.load();
  await autosave.save(drawing("meanwhile"));
  await autosave.adopt();
  expect(browser.names()).toEqual(["old"]);
  await autosave.save(drawing("old, changed"));
  expect(browser.names()).toEqual(["old, changed"]);
  expect(browser.holders.size).toBe(1);
});

test("a reloaded page waits for its own claims to be gone, and for no other's", async () => {
  const browser = new FakeBrowser();
  const other = open(browser);
  await other.autosave.save(drawing("other"));
  const { tab, autosave } = open(browser);
  await autosave.save(drawing("mine"));
  tab.die();
  const reloaded = open(browser, tab.remembered());
  expect((await reloaded.autosave.load())?.name).toBe("mine");
  expect(reloaded.tab.waits).toEqual([0, RELOAD_WAIT_MS]);
});

test("a slot that cannot be read or cleared hides no other, and is left for another tab", async () => {
  const browser = new FakeBrowser();
  for (const [name, exported] of [
    ["good", false],
    ["unreadable", false],
    ["saved", true],
    ["good too", false],
  ] as const) {
    const { tab, autosave } = open(browser);
    await autosave.save(drawing(name, exported));
    tab.die();
  }
  browser.unreadable.add(browser.slotOf("unreadable"));
  browser.undeletable.add(browser.slotOf("saved"));
  const { tab, autosave } = open(browser);
  expect((await autosave.load())?.name).toBe("good too");
  // It has the slot it offers, and no other.
  expect([...browser.holders]).toEqual([[browser.slotOf("good too"), tab]]);
  expect((await open(browser).autosave.load())?.name).toBe("good");

  // Read again, it is offered.
  browser.unreadable.clear();
  expect((await open(browser).autosave.load())?.name).toBe("unreadable");
});

test("without locks, another tab's drawing is offered and never changed (#579)", async () => {
  for (const answer of ["adopt", "discard"] as const) {
    const browser = new FakeBrowser();
    browser.locks = false;
    const a = open(browser);
    await a.autosave.save(drawing("a"));
    const saved = open(browser);
    await saved.autosave.save(drawing("saved", true));
    const before = new Map(browser.records);

    // Nothing says whether A is open. It is, and this is its only backup.
    const b = open(browser);
    await b.autosave.save(drawing("b"));
    expect((await b.autosave.load())?.name).toBe("a");
    await b.autosave[answer]();
    for (const [slot, record] of before) expect(browser.records.get(slot)).toBe(record);
    expect(browser.names()).toEqual(answer === "adopt" ? ["a", "a", "saved"] : ["a", "b", "saved"]);

    // Answered, it is not offered to B again; what A draws next is.
    expect(await b.autosave.load()).toBeUndefined();
    await b.autosave.save(drawing("b, changed"));
    await b.autosave.clear();
    expect(browser.names()).toEqual(["a", "saved"]);
    await a.autosave.save(drawing("a, changed"));
    expect((await b.autosave.load())?.name).toBe("a, changed");
  }
});

test("without locks, an answer holds where the tab's storage refuses it (#579)", async () => {
  const refuse = () => {
    throw new DOMException("The quota has been exceeded.", "QuotaExceededError");
  };
  vi.stubGlobal("navigator", {});
  vi.stubGlobal("sessionStorage", { getItem: () => null, setItem: refuse });
  try {
    for (const answer of ["adopt", "discard"] as const) {
      const browser = new FakeBrowser();
      browser.locks = false;
      const a = open(browser);
      await a.autosave.save(drawing("a"));
      const b = new SlotAutosave(browser, webLockClaims);
      expect((await b.load())?.name).toBe("a");
      await b[answer]();
      const offered = await b.load();
      expect(offered, answer).toBeUndefined();
      // What A draws next is another drawing.
      await a.autosave.save(drawing("a, changed"));
      expect((await b.load())?.name).toBe("a, changed");
    }
  } finally {
    vi.unstubAllGlobals();
  }
});
