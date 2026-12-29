// Browser facilities the CAD core cannot reach: files, confirmation prompts,
// and the autosave slot. Behind an interface so the app logic can be tested
// without a browser (dependency inversion).

import { type DocumentFormat } from "../cad/engine";
import { browserPdfReader } from "../renderer/pdf-reader";
import { browserPictureDecoder } from "../renderer/picture-decoder";
import { SlotAutosave, webLockClaims, type SlotStorage } from "./autosave";
import { keptByBrowser } from "./browser-storage";
import { countEvent, type Count } from "./counts";
import type { PdfReader, PictureDecoder } from "./pictures";

/** A file the browser can find again: its name, and its handle when the browser gives one. */
export interface FileTarget {
  readonly name: string;
  /** The File System Access handle, where the browser has the API (DESIGN §25.3). */
  readonly handle?: FileSystemFileHandle;
}

export interface PickedFile {
  readonly name: string;
  readonly bytes: Uint8Array;
  /** Where the file is, when it can be written back to. */
  readonly target?: FileTarget;
}

/**
 * How files are opened and saved. Two implementations: the universal one
 * — a file input to open, a download to save — and the one for browsers
 * with the File System Access API, which write back to the file they opened.
 * The app chooses by capability, never by user agent.
 */
/** What a file is written from: text, or the bytes of a binary format. */
export type FileContent = string | Uint8Array<ArrayBuffer>;

export interface FileAccess {
  // What is written to one file is written in the order it was asked for,
  // so the newest is what the file holds (#574).

  /** Whether a saved file can be written again without asking where. */
  readonly writesBack: boolean;
  /** Lets the user choose a file. Resolves to `undefined` if they cancel. */
  open(accept: string): Promise<PickedFile | undefined>;
  /**
   * Saves `content` to a file the user chooses — a dialog, or a download
   * where there is none — and says where it went; `undefined` if they
   * cancelled. A drawing names its `format` (#319), and is never written to
   * a file named as another's (#576): it rejects.
   */
  saveAs(
    suggestedName: string,
    content: FileContent,
    mimeType: string,
    format?: DocumentFormat,
  ): Promise<FileTarget | undefined>;
  /**
   * Writes `content`, a drawing in `format`, back to `target`. `false` when
   * the browser would not, or the file is named as another format's — one
   * opened may be, for OPEN reads the format from the bytes (#576) — so the
   * caller asks where instead.
   */
  write(target: FileTarget, content: FileContent, format: DocumentFormat): Promise<boolean>;
}

/** The drawing as last kept in the browser (DESIGN §25; ADR-0019). */
export interface AutosaveRecord {
  /** The file the drawing came from or was saved to, if any. */
  readonly name: string | undefined;
  /** Its handle, where the browser gave one, so a recovered drawing knows its file. */
  readonly handle?: FileSystemFileHandle;
  /**
   * The format of the drawing's own file, which what is kept, always DXF,
   * does not say (#575). None in a record kept before it was written.
   */
  readonly format?: DocumentFormat;
  /** What the drawing's file held that the drawing does not: a save warns of it. */
  readonly losses?: readonly string[];
  /** The drawing as DXF, in UTF-8 bytes: what the engine writes in slices (ADR-0024) and reads back. */
  readonly bytes: Uint8Array;
  /** When it was kept, in milliseconds since the epoch. */
  readonly savedAt: number;
  /** Whether a file holds this state too: then there is nothing to recover. */
  readonly exported: boolean;
}

/**
 * Browser storage for the autosave: a slot for this tab's drawing, and those
 * that tabs no longer open left behind (#577, #579).
 */
export interface AutosaveStore {
  /** The newest drawing left behind that no file holds; it is this tab's to adopt or discard. */
  load(): Promise<AutosaveRecord | undefined>;
  /** Keeps this tab's drawing, in place of what it kept before. */
  save(record: AutosaveRecord): Promise<void>;
  /** Forgets this tab's drawing. */
  clear(): Promise<void>;
  /** Makes what `load` gave this tab's drawing, in place of what it kept before. */
  adopt(): Promise<void>;
  /** Forgets what `load` gave; where it may be another open tab's, only stops offering it here. */
  discard(): Promise<void>;
}

/** The look of the shell and the drawing area (DESIGN §7.1: theme is UI state). */
export type Theme = "dark" | "light";

/** What the browser keeps between sessions, for the user (#186). Nothing leaves the browser (§45). */
export interface Settings {
  /** The drafting toggles as last left, as their bits. */
  readonly toggles: number;
  /** The unit a new drawing starts in, as its suffix; empty for unitless. */
  readonly unit: string;
  /** The user's command aliases, one per line as `alias, command`. */
  readonly aliases: string;
  /** How long after the last change the drawing is kept. */
  readonly autosaveDelayMs: number;
  readonly theme: Theme;
  /** The longest side, in pixels, a picture is made at (ADR-0042 §3). */
  readonly pictureSide: number;
}

/** Where the settings are kept: all of them, or nothing yet. */
export interface SettingsStore {
  load(): Partial<Settings>;
  save(settings: Settings): void;
}

export interface HostServices {
  readonly files: FileAccess;
  /** Asks a yes/no question. */
  confirm(message: string): boolean;
  /** Where the autosave is kept. */
  readonly autosave: AutosaveStore;
  /** Where the settings are kept. */
  readonly settings: SettingsStore;
  /** What reads a picture the user picks (ADR-0042 §3). */
  readonly pictures: PictureDecoder;
  /** What reads a PDF the user picks, a page of which becomes a picture (#528). */
  readonly pdf: PdfReader;
  /** Gives the document its theme; the renderer reads the palette again afterwards. */
  applyTheme(theme: Theme): void;
  /** Loads the page afresh: a new engine, and the kept drawing offered back. */
  reload(): void;
  /** Adds one to an event the site counts, if it does (ADR-0043). */
  readonly count: Count;
}

// ── files: the universal path ──

/**
 * The universal browser path (DESIGN §25): a plain file input to open and a
 * download to save. It needs no special capability, no server, and no account.
 */
export const downloadFiles: FileAccess = {
  writesBack: false,

  open(accept) {
    return new Promise((resolve) => {
      const input = document.createElement("input");
      input.type = "file";
      input.accept = accept;
      input.addEventListener("change", () => {
        const file = input.files?.[0];
        if (!file) {
          resolve(undefined);
          return;
        }
        // One that cannot be read rejects, for the caller to say so (#586).
        resolve(
          file.arrayBuffer().then((buffer) => ({ name: file.name, bytes: new Uint8Array(buffer) })),
        );
      });
      input.addEventListener("cancel", () => resolve(undefined));
      input.click();
    });
  },

  saveAs(suggestedName, content, mimeType) {
    const url = URL.createObjectURL(new Blob([content], { type: mimeType }));
    const link = document.createElement("a");
    link.href = url;
    link.download = suggestedName;
    link.click();
    URL.revokeObjectURL(url);
    return Promise.resolve({ name: suggestedName });
  },

  write() {
    return Promise.resolve(false);
  },
};

// ── files: the File System Access path ──

/** The picker's description of the files it shows. */
const DXF_TYPES = [{ description: "DXF drawing", accept: { "application/dxf": [".dxf"] } }];
/** The drawing formats a save offers (#319), one picker type each. */
const DRAWING_FORMAT_TYPES: Record<DocumentFormat, FilePickerAcceptType> = {
  dxf: { description: "DXF drawing (R2000)", accept: { "application/dxf": [".dxf"] } },
  dwg2000: { description: "DWG drawing (AutoCAD 2000)", accept: { "application/acad": [".dwg"] } },
  dwg2004: { description: "DWG drawing (AutoCAD 2004)", accept: { "application/acad": [".dwg"] } },
  dwg2007: { description: "DWG drawing (AutoCAD 2007)", accept: { "application/acad": [".dwg"] } },
};
/** What OPEN and INSERT show (#318, #585): DXF and DWG; the format is read from the bytes. */
const DRAWING_TYPES = [
  {
    description: "Drawings",
    accept: { "application/dxf": [".dxf"], "application/acad": [".dwg"] },
  },
];
const PDF_TYPES = [{ description: "PDF plot", accept: { "application/pdf": [".pdf"] } }];
const BRIEF_TYPES = [
  { description: "Floor-plan brief", accept: { "application/json": [".json"] } },
];
const PICTURE_TYPES: FilePickerAcceptType[] = [
  {
    description: "Pictures",
    accept: {
      "image/*": [".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".heic", ".avif"],
      "application/pdf": [".pdf"],
    },
  },
];

/** What the open picker offers for an `accept` list: a brief, a picture, or drawings. */
function openTypesFor(accept: string): FilePickerAcceptType[] {
  if (accept.includes(".json")) return BRIEF_TYPES;
  return accept.includes("image/") ? PICTURE_TYPES : DRAWING_TYPES;
}

/**
 * What the save picker offers for a file of this type (#187: plots are
 * PDFs): for a drawing, the format it is written in and no other (#576).
 * SAVEAS has asked which, and the picker would not say what was chosen.
 */
export function saveTypesFor(mimeType: string, format?: DocumentFormat): FilePickerAcceptType[] {
  if (mimeType === "application/pdf") return PDF_TYPES;
  if (format === undefined) return DXF_TYPES;
  return [DRAWING_FORMAT_TYPES[format]];
}

/** Whether a file of this name is one of `format`, by its extension. */
export function isNamedAs(name: string, format: DocumentFormat): boolean {
  return name.toLowerCase().endsWith(format === "dxf" ? ".dxf" : ".dwg");
}

/** Whether a file of this name is one of the other kind than `format`: no drawing is written to it (#576). */
function isNamedAsAnother(name: string, format: DocumentFormat): boolean {
  return isNamedAs(name, format === "dxf" ? "dwg2000" : "dxf");
}

/** A cancelled picker rejects with an AbortError: that is an answer, not a failure. */
function cancelled(error: unknown): boolean {
  return error instanceof DOMException && error.name === "AbortError";
}

/**
 * Whether the browser refused to show a picker, or its question about a file,
 * because no key press or click of the user's was recent enough.
 */
export function lacksClick(error: unknown): boolean {
  return error instanceof DOMException && error.name === "SecurityError";
}

/** Whether the handle may be written, asking the user if the browser wants that. */
async function mayWrite(handle: FileSystemFileHandle): Promise<boolean> {
  const options = { mode: "readwrite" } as const;
  if ((await handle.queryPermission?.(options)) === "granted") return true;
  return (await handle.requestPermission?.(options)) === "granted";
}

/** The writes under way, each with its file, in the order they were asked for. */
const writes = new Set<{ handle: FileSystemFileHandle; done: Promise<unknown> }>();

/** Runs `work`, which writes to `handle`'s file, once every write to that file asked for before is done. */
async function inTurn<T>(handle: FileSystemFileHandle, work: () => Promise<T>): Promise<T> {
  const before = [...writes];
  const run = async () => {
    for (const write of before) {
      if (await write.handle.isSameEntry(handle)) await write.done;
    }
    return work();
  };
  const done = run();
  const write = { handle, done: done.catch(() => undefined) };
  writes.add(write);
  try {
    return await done;
  } finally {
    writes.delete(write);
  }
}

async function writeThrough(handle: FileSystemFileHandle, content: FileContent): Promise<void> {
  const writable = await handle.createWritable();
  await writable.write(content);
  await writable.close();
}

/**
 * Where the browser has `showOpenFilePicker` and `showSaveFilePicker`
 * (DESIGN §25.3): the opened file is kept as a handle and written back to.
 */
export const fileSystemAccessFiles: FileAccess = {
  writesBack: true,

  async open(accept) {
    const picker = window.showOpenFilePicker;
    if (!picker) return undefined;
    try {
      const [handle] = await picker.call(window, { types: openTypesFor(accept), multiple: false });
      if (!handle) return undefined;
      const file = await handle.getFile();
      return {
        name: file.name,
        bytes: new Uint8Array(await file.arrayBuffer()),
        target: { name: file.name, handle },
      };
    } catch (error) {
      if (cancelled(error)) return undefined;
      throw error;
    }
  },

  async saveAs(suggestedName, content, mimeType, format) {
    const picker = window.showSaveFilePicker;
    if (!picker) return undefined;
    try {
      const handle = await picker.call(window, {
        suggestedName,
        types: saveTypesFor(mimeType, format),
      });
      // The name can still be typed as the other kind's.
      if (format !== undefined && isNamedAsAnother(handle.name, format)) {
        throw new Error(
          `${handle.name} is not a name for a ${format === "dxf" ? "DXF" : "DWG"}: SAVEAS writes another format`,
        );
      }
      await inTurn(handle, () => writeThrough(handle, content));
      return { name: handle.name, handle };
    } catch (error) {
      if (cancelled(error)) return undefined;
      throw error;
    }
  },

  async write(target, content, format) {
    const { handle } = target;
    if (!handle || isNamedAsAnother(handle.name, format)) return false;
    // Asked before its turn comes: a question is shown only while the key
    // press that led to it is recent, and the write before may be slow.
    const allowed = mayWrite(handle);
    const written = inTurn(handle, async () => {
      if (!(await allowed)) return false;
      await writeThrough(handle, content);
      return true;
    });
    written.catch(() => undefined);
    return (await allowed) && written;
  },
};

/** The path this browser offers: write-back where the API is, downloads elsewhere. */
export function fileAccessForThisBrowser(): FileAccess {
  return typeof window !== "undefined" &&
    typeof window.showSaveFilePicker === "function" &&
    typeof window.showOpenFilePicker === "function"
    ? fileSystemAccessFiles
    : downloadFiles;
}

// ── the autosave's slots ──

const DB_NAME = "cadslate2d";
const AUTOSAVE_STORE = "autosave";

function openDatabase(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB_NAME, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(AUTOSAVE_STORE);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

/** One transaction on the autosave store, resolved when it is durable. */
async function autosaveTransaction<T>(
  mode: IDBTransactionMode,
  act: (store: IDBObjectStore) => IDBRequest<T>,
): Promise<T> {
  const db = await openDatabase();
  try {
    return await new Promise<T>((resolve, reject) => {
      const transaction = db.transaction(AUTOSAVE_STORE, mode);
      const request = act(transaction.objectStore(AUTOSAVE_STORE));
      transaction.oncomplete = () => resolve(request.result);
      transaction.onerror = () => reject(transaction.error);
      transaction.onabort = () => reject(transaction.error);
    });
  } finally {
    db.close();
  }
}

/**
 * The autosave in IndexedDB (ADR-0019): one record per slot, written whole.
 * Available on every browser's main thread, which the OPFS writable stream
 * is not; a 16 MB drawing is written in well under a frame's worth of
 * main-thread time. A file handle in the record survives the reload with it.
 */
const indexedDbSlots: SlotStorage = {
  async keys() {
    const keys = await autosaveTransaction("readonly", (store) => store.getAllKeys());
    return keys.filter((key) => typeof key === "string");
  },
  async get(key) {
    const stored = await autosaveTransaction<
      (AutosaveRecord & { readonly text?: string }) | undefined
    >("readonly", (store) => store.get(key));
    if (!stored) return undefined;
    // A record kept before the snapshot was bytes holds the DXF as text.
    if (stored.bytes === undefined && typeof stored.text === "string") {
      return { ...stored, bytes: new TextEncoder().encode(stored.text) };
    }
    return stored;
  },
  async put(key, record) {
    await autosaveTransaction("readwrite", (store) => store.put(record, key));
  },
  async delete(key) {
    await autosaveTransaction("readwrite", (store) => store.delete(key));
  },
};

let autosave: AutosaveStore | undefined;
/** This tab's autosave, made on first use, when there is a tab. */
export function indexedDbAutosave(): AutosaveStore {
  autosave ??= new SlotAutosave(indexedDbSlots, webLockClaims);
  return autosave;
}

let chosenFiles: FileAccess | undefined;

// ── settings: a small JSON record in localStorage ──

const SETTINGS_KEY = "cadslate2d.settings";

/** Reads the kept settings, taking only what is of the right shape; absent or unreadable storage is nothing kept. */
export function parseSettings(text: string | null): Partial<Settings> {
  if (!text) return {};
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch {
    return {};
  }
  if (typeof raw !== "object" || raw === null) return {};
  const record = raw as Record<string, unknown>;
  const settings: Record<string, unknown> = {};
  if (typeof record.toggles === "number") settings.toggles = record.toggles;
  if (typeof record.unit === "string") settings.unit = record.unit;
  if (typeof record.aliases === "string") settings.aliases = record.aliases;
  if (typeof record.autosaveDelayMs === "number" && record.autosaveDelayMs >= 0)
    settings.autosaveDelayMs = record.autosaveDelayMs;
  if (record.theme === "dark" || record.theme === "light") settings.theme = record.theme;
  if (typeof record.pictureSide === "number" && Number.isFinite(record.pictureSide))
    settings.pictureSide = record.pictureSide;
  return settings as Partial<Settings>;
}

export const localStorageSettings: SettingsStore = {
  load: () => parseSettings(keptByBrowser.read(SETTINGS_KEY)),
  // Storage that refuses — private mode, a full quota — loses the preference, not the drawing.
  save: (settings) => keptByBrowser.write(SETTINGS_KEY, JSON.stringify(settings)),
};

export const browserHost: HostServices = {
  // Chosen on first use, when there is a window to ask.
  get files() {
    chosenFiles ??= fileAccessForThisBrowser();
    return chosenFiles;
  },

  confirm(message) {
    return window.confirm(message);
  },

  get autosave() {
    return indexedDbAutosave();
  },
  settings: localStorageSettings,
  pictures: browserPictureDecoder,
  pdf: browserPdfReader,
  applyTheme(theme) {
    document.documentElement.dataset.theme = theme;
  },
  reload: () => window.location.reload(),
  count: countEvent,
};
