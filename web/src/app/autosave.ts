// The autosave's slots (ADR-0019): each open tab keeps its drawing in one of
// its own, and holds a claim on it for as long as the tab lives. A slot that
// no tab claims was left behind — a tab closed, a browser crashed — and is
// what a start offers back; one that is claimed is another tab's, and is
// neither offered nor cleared (#579).

import type { AutosaveRecord, AutosaveStore } from "./host-services";

/** The records by slot. */
export interface SlotStorage {
  keys(): Promise<string[]>;
  get(key: string): Promise<AutosaveRecord | undefined>;
  put(key: string, record: AutosaveRecord): Promise<void>;
  delete(key: string): Promise<void>;
}

/** Which slots belong to a living tab. */
export interface SlotClaims {
  /**
   * Whether a claim given says that no other open tab has the slot. Where
   * nothing can say so, every slot but this tab's own may be another's only
   * backup, and is read and never changed.
   */
  readonly exclusive: boolean;
  /**
   * Claims `slot` for this tab until the function returned is called or the
   * tab goes; `undefined` when another tab holds it, still, after `waitMs`.
   */
  claim(slot: string, waitMs: number): Promise<(() => void) | undefined>;
  /** The slots this tab claimed, as it last said, through a reload too. */
  remembered(): string[];
  remember(slots: string[]): void;
  /** Whether this tab was offered what `slot` held at `savedAt`, and is done with it. */
  answered(slot: string, savedAt: number): boolean;
  answer(slot: string, savedAt: number): void;
}

/** A slot no open tab is known to have, and what it holds. */
interface LeftBehind {
  readonly slot: string;
  readonly record: AutosaveRecord;
}

/** How long a reloaded page waits for the claims of the page it was to be gone. */
export const RELOAD_WAIT_MS = 1000;

function newSlot(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return `tab-${Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("")}`;
}

export class SlotAutosave implements AutosaveStore {
  readonly #storage: SlotStorage;
  readonly #claims: SlotClaims;
  /** What gives up each slot this tab claimed. */
  readonly #held = new Map<string, () => void>();
  /** What this tab had claimed before it was reloaded. */
  readonly #before: ReadonlySet<string>;
  #own: string | undefined;
  #offered: LeftBehind | undefined;
  /** The newest piece of work, settled: one at a time, in the order asked. */
  #last: Promise<unknown> = Promise.resolve();

  constructor(storage: SlotStorage, claims: SlotClaims) {
    this.#storage = storage;
    this.#claims = claims;
    this.#before = new Set(claims.remembered());
  }

  load(): Promise<AutosaveRecord | undefined> {
    return this.#next(async () => {
      const slots = (await this.#storage.keys()).filter((slot) => slot !== this.#own);
      const found = await Promise.all(slots.map((slot) => this.#leftBehind(slot)));
      const [newest, ...others] = found
        .filter((each) => each !== undefined)
        .sort((a, b) => b.record.savedAt - a.record.savedAt);
      others.forEach(({ slot }) => this.#release(slot));
      this.#offered = newest;
      return newest?.record;
    });
  }

  save(record: AutosaveRecord): Promise<void> {
    return this.#next(async () => this.#storage.put(await this.#ownSlot(), record));
  }

  clear(): Promise<void> {
    return this.#next(async () => {
      if (this.#own !== undefined) await this.#storage.delete(this.#own);
    });
  }

  adopt(): Promise<void> {
    return this.#next(async () => {
      const [mine, offered] = [this.#own, this.#offered];
      if (offered === undefined) return;
      this.#offered = undefined;
      if (!this.#claims.exclusive) {
        // It may be another tab's: this one keeps a copy.
        await this.#storage.put(await this.#ownSlot(), offered.record);
        this.#claims.answer(offered.slot, offered.record.savedAt);
        return;
      }
      this.#own = offered.slot;
      if (mine !== undefined) await this.#remove(mine);
    });
  }

  discard(): Promise<void> {
    return this.#next(async () => {
      const offered = this.#offered;
      this.#offered = undefined;
      if (offered === undefined) return;
      if (this.#claims.exclusive) await this.#remove(offered.slot);
      else this.#claims.answer(offered.slot, offered.record.savedAt);
    });
  }

  #next<T>(work: () => Promise<T>): Promise<T> {
    const done = this.#last.then(work);
    this.#last = done.catch(() => undefined);
    return done;
  }

  /**
   * `slot`, claimed, and its record; nothing, and no claim, when a tab has
   * it, a file has the drawing, or it cannot be read — which says nothing
   * of the other slots.
   */
  async #leftBehind(slot: string): Promise<LeftBehind | undefined> {
    try {
      if (!this.#claims.exclusive) {
        const record = await this.#storage.get(slot);
        const offers = record && !record.exported && !this.#claims.answered(slot, record.savedAt);
        return offers ? { slot, record } : undefined;
      }
      if (!(await this.#claim(slot, this.#before.has(slot) ? RELOAD_WAIT_MS : 0))) return undefined;
      const record = await this.#storage.get(slot);
      if (record && !record.exported) return { slot, record };
      await this.#remove(slot);
    } catch {
      this.#release(slot);
    }
    return undefined;
  }

  async #ownSlot(): Promise<string> {
    if (this.#own === undefined) {
      this.#own = newSlot();
      await this.#claim(this.#own, 0);
    }
    return this.#own;
  }

  async #claim(slot: string, waitMs: number): Promise<boolean> {
    if (this.#held.has(slot)) return true;
    const release = await this.#claims.claim(slot, waitMs);
    if (!release) return false;
    this.#held.set(slot, release);
    this.#claims.remember([...this.#held.keys()]);
    return true;
  }

  #release(slot: string): void {
    this.#held.get(slot)?.();
    this.#held.delete(slot);
    this.#claims.remember([...this.#held.keys()]);
  }

  async #remove(slot: string): Promise<void> {
    // Not deleted, it is still nobody's: another tab may offer it.
    try {
      await this.#storage.delete(slot);
    } finally {
      this.#release(slot);
    }
  }
}

const REMEMBERED_KEY = "cadslate2d.autosave-slots";
const ANSWERED_KEY = "cadslate2d.autosave-answered";

/** What this page has answered, by slot: storage may refuse to hold it, and the answer still stands. */
const answers = new Map<string, number>();

/**
 * Claims as Web Locks, which the browser lets go of when a page is gone,
 * however it went. A browser without them cannot say which tab is open: the
 * tabs then see each other's drawings, and leave them alone.
 */
export const webLockClaims: SlotClaims = {
  get exclusive() {
    // Absent in an insecure context, whatever the type says.
    return (navigator.locks as LockManager | undefined) !== undefined;
  },

  claim(slot, waitMs) {
    if (!webLockClaims.exclusive) return Promise.resolve(() => undefined);
    const options: LockOptions =
      waitMs > 0 ? { signal: AbortSignal.timeout(waitMs) } : { ifAvailable: true };
    return new Promise((resolve) => {
      navigator.locks
        .request(`cadslate2d.autosave.${slot}`, options, (lock) => {
          if (!lock) {
            resolve(undefined);
            return undefined;
          }
          // Held until this promise is settled.
          return new Promise<void>((release) => resolve(release));
        })
        // The wait is over, and another tab has it still.
        .catch(() => resolve(undefined));
    });
  },

  // A tab's own storage, which a reload keeps. A duplicated tab starts with
  // a copy of it: the claims are the other's then, and are not given.
  remembered() {
    try {
      const slots: unknown = JSON.parse(sessionStorage.getItem(REMEMBERED_KEY) ?? "[]");
      return Array.isArray(slots) ? slots.filter((slot) => typeof slot === "string") : [];
    } catch {
      return [];
    }
  },

  remember(slots) {
    try {
      sessionStorage.setItem(REMEMBERED_KEY, JSON.stringify(slots));
    } catch {
      // Storage that refuses: a reload may not wait for the page before it.
    }
  },

  // This tab's alone: what one tab is done with may be all another has.
  answered(slot, savedAt) {
    if (answers.get(slot) === savedAt) return true;
    try {
      return sessionStorage.getItem(`${ANSWERED_KEY}.${slot}`) === String(savedAt);
    } catch {
      return false;
    }
  },

  answer(slot, savedAt) {
    answers.set(slot, savedAt);
    try {
      sessionStorage.setItem(`${ANSWERED_KEY}.${slot}`, String(savedAt));
    } catch {
      // Storage that refuses: it is offered again after a reload, and not before.
    }
  },
};
