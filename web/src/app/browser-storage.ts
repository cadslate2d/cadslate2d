// The browser's small text storage, which may not be there: a browser set to
// block a site's data throws at the very mention of it, and a full or private
// one refuses to write (#581). Then nothing is kept, and the program goes on.
// This is the only module that names `localStorage` or `sessionStorage`; the
// lint rules hold the others to it.

/** Text kept by key; `null` is nothing kept. */
export interface KeptText {
  read(key: string): string | null;
  /** Keeps `value`, or with `null` nothing any longer. */
  write(key: string, value: string | null): void;
}

/** `storage` is asked for at each use: where it is blocked, asking is what throws. */
function keptIn(storage: () => Storage): KeptText {
  return {
    read(key) {
      try {
        return storage().getItem(key);
      } catch {
        return null;
      }
    },
    write(key, value) {
      try {
        if (value === null) storage().removeItem(key);
        else storage().setItem(key, value);
      } catch {
        // Forgotten when the page goes; what it says now still holds.
      }
    },
  };
}

/** Kept by the browser from one visit to the next. */
export const keptByBrowser = keptIn(() => localStorage);

/** Kept by this tab, through a reload, until it is closed. */
export const keptByTab = keptIn(() => sessionStorage);
