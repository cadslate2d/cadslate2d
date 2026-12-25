import { expect, test } from "vitest";
import { RELOAD_WAIT_MS, SlotAutosave, type SlotClaims, type SlotStorage } from "./autosave";
import type { AutosaveRecord } from "./host-services";

/** A browser: its storage, and who holds each slot. */
class FakeBrowser implements SlotStorage {
  readonly records = new Map<string, AutosaveRecord>();
  readonly holders = new Map<string, FakeTab>();

  keys = () => Promise.resolve([...this.records.keys()]);
  get = (key: string) => Promise.resolve(this.records.get(key));
  put = (key: string, record: AutosaveRecord) => {
    this.records.set(key, record);
    return Promise.resolve();
  };
  delete = (key: string) => {
    this.records.delete(key);
    return Promise.resolve();
  };

  names = () => [...this.records.values()].map((record) => record.name).sort();
}

/** One tab of it. */
class FakeTab implements SlotClaims {
  readonly #browser: FakeBrowser;
  #slots: string[];
  waits: number[] = [];

  constructor(browser: FakeBrowser, slots: string[] = []) {
    this.#browser = browser;
    this.#slots = slots;
  }

  claim(slot: string, waitMs: number): Promise<(() => void) | undefined> {
    this.waits.push(waitMs);
    const { holders } = this.#browser;
    if (holders.has(slot)) return Promise.resolve(undefined);
    holders.set(slot, this);
    return Promise.resolve(() => void holders.delete(slot));
  }
  remembered = () => this.#slots;
  remember = (slots: string[]) => {
    this.#slots = slots;
  };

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
