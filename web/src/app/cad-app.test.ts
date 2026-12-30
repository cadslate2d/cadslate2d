import { readFile } from "node:fs/promises";
import { beforeAll, describe, expect, test, vi } from "vitest";
import {
  CadEngine,
  Dirty,
  EngineFailure,
  KeyAction,
  ToggleBit,
  type DocumentFormat,
} from "../cad/engine";
import { loadEngineForTests } from "../cad/test-support";
import {
  AUTOSAVE_DELAY_MS,
  CadApp,
  DISCARD_CHANGES_MESSAGE,
  POINTER_REST_MS,
  SNAPSHOT_SLICE,
} from "./cad-app";
import type {
  AutosaveRecord,
  AutosaveStore,
  FileAccess,
  FileContent,
  FileTarget,
} from "./host-services";
import type { CountedEvent } from "./counted-events";
import { commands, DEFAULTS } from "../flange/flange";
import { downloadFiles, fileSystemAccessFiles, parseSettings, saveTypesFor } from "./host-services";
import { PAUSE, SELECTION } from "./macro";
import type { HostServices, PickedFile, Settings, SettingsStore, Theme } from "./host-services";
import type { DecodedPicture, PdfDocument, PdfReader, PictureDecoder } from "./pictures";

beforeAll(loadEngineForTests);

const encode = (text: string) => new TextEncoder().encode(text);
/** The first six bytes of a file as text: a DWG's version id. */
const signature = (bytes: Uint8Array | undefined) =>
  bytes === undefined ? undefined : new TextDecoder().decode(bytes.subarray(0, 6));

/** A DXF file from `code value` pairs. */
const dxf = (...groups: [number, string][]) =>
  groups.map(([code, value]) => `${code}\n${value}\n`).join("");

const LINE: [number, string][] = [
  [0, "LINE"],
  [8, "0"],
  [10, "0.0"],
  [20, "0.0"],
  [11, "100.0"],
  [21, "50.0"],
];
const cleanFile = dxf([0, "SECTION"], [2, "ENTITIES"], ...LINE, [0, "ENDSEC"], [0, "EOF"]);
const mixedFile = dxf(
  [0, "SECTION"],
  [2, "ENTITIES"],
  ...LINE,
  [0, "TRACE"],
  [70, "8"],
  [0, "ENDSEC"],
  [0, "EOF"],
);

/**
 * A saved file's text: a DXF's bytes as a DXF reader reads them — UTF-8, or
 * its code page, Windows-1252 (#358); none for a DWG's.
 */
function textOf(content: string | Uint8Array): string {
  if (typeof content === "string") return content;
  if (new TextDecoder().decode(content.subarray(0, 4)) === "AC10") return "";
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(content);
  } catch {
    return new TextDecoder("windows-1252").decode(content);
  }
}

/** What this tab keeps, and what tabs no longer open left behind, in memory, counting what was written. */
class FakeAutosave implements AutosaveStore {
  record: AutosaveRecord | undefined;
  /** Newest first. */
  leftBehind: AutosaveRecord[] = [];
  saves = 0;
  load(): Promise<AutosaveRecord | undefined> {
    return Promise.resolve(this.leftBehind[0]);
  }
  adopt(): Promise<void> {
    this.record = this.leftBehind.shift();
    return Promise.resolve();
  }
  discard(): Promise<void> {
    this.leftBehind.shift();
    return Promise.resolve();
  }
  save(record: AutosaveRecord): Promise<void> {
    this.saves += 1;
    this.record = record;
    return Promise.resolve();
  }
  clear(): Promise<void> {
    this.record = undefined;
    return Promise.resolve();
  }
}

/** Files in memory: a download path or a write-back path, as the test says. */
class FakeFiles implements FileAccess {
  writesBack = false;
  fileToPick: PickedFile | undefined;
  picks = 0;
  /** What `saveAs` was asked for: a download, or a picker. A DXF travels as text, a DWG as bytes. */
  saved: { name: string; text: string; bytes?: Uint8Array; mimeType: string; format?: string }[] =
    [];
  /** What was written back to a target. */
  written: { name: string; text: string; bytes?: Uint8Array }[] = [];
  writeAnswer = true;
  /** The name the user gives in the save dialog, when not the one suggested. */
  nameChosen: string | undefined;
  /** What a write waits for before it is done: a slow drive, a permission prompt (#574). */
  held: Promise<void> | undefined;
  /** What the browser throws when it is asked to write: a full disk, say (#410). */
  refusal: Error | undefined;
  /** How often it was asked where to save, whatever came of it. */
  asked = 0;

  /** What a pick waits for before it is read: a large file, a slow drive. */
  reading: Promise<void> | undefined;
  /** What the browser throws when the file picked cannot be read. */
  unreadable: Error | undefined;

  open(): Promise<PickedFile | undefined> {
    this.picks += 1;
    if (this.unreadable) return Promise.reject(this.unreadable);
    const file = this.fileToPick;
    return this.reading ? this.reading.then(() => file) : Promise.resolve(file);
  }

  saveAs(
    name: string,
    content: FileContent,
    mimeType: string,
    format?: string,
  ): Promise<FileTarget | undefined> {
    this.asked += 1;
    if (this.refusal) return Promise.reject(this.refusal);
    const text = textOf(content);
    const bytes = typeof content === "string" ? undefined : content;
    this.saved.push({ name, text, bytes, mimeType, format });
    const target = { name: this.nameChosen ?? name };
    return this.held ? this.held.then(() => target) : Promise.resolve(target);
  }

  write(target: FileTarget, content: FileContent): Promise<boolean> {
    if (this.refusal) return Promise.reject(this.refusal);
    if (!this.writeAnswer) return Promise.resolve(false);
    const text = textOf(content);
    const bytes = typeof content === "string" ? undefined : content;
    this.written.push({ name: target.name, text, bytes });
    return this.held ? this.held.then(() => true) : Promise.resolve(true);
  }
}

class FakeSettings implements SettingsStore {
  kept: Partial<Settings> = {};
  saves = 0;

  load(): Partial<Settings> {
    return this.kept;
  }

  save(settings: Settings): void {
    this.kept = settings;
    this.saves += 1;
  }
}

/** A JPEG's start and frame header, `width` × `height` in colour: all the engine reads of one. */
function jpegHeader(width: number, height: number): Uint8Array {
  return new Uint8Array([
    0xff,
    0xd8,
    0xff,
    0xe0,
    0x00,
    0x04,
    0x4a,
    0x46,
    0xff,
    0xc0,
    0x00,
    0x0b,
    8,
    height >> 8,
    height & 0xff,
    width >> 8,
    width & 0xff,
    3,
    1,
    0x11,
    0,
  ]);
}

/**
 * The browser's decoder, faked: a picture of `size`, in `grey` or colour,
 * whatever the bytes. What it is asked to draw is what the host decided.
 */
class FakeDecoder implements PictureDecoder {
  size: [number, number] = [4000, 3000];
  grey = false;
  refusal: Error | undefined;
  /** What it was asked for: pixels for a PNG, or a JPEG, at a size. */
  asked: string[] = [];

  decode(): Promise<DecodedPicture> {
    if (this.refusal) return Promise.reject(this.refusal);
    const [width, height] = this.size;
    return Promise.resolve({
      width,
      height,
      pixels: (w: number, h: number) => {
        this.asked.push(`pixels ${w} × ${h}`);
        const data = new Uint8ClampedArray(w * h * 4);
        for (let i = 0; i < w * h; i += 1) {
          data.set(this.grey ? [90, 90, 90, 255] : [200, 30, (i * 7) % 256, 255], i * 4);
        }
        return data;
      },
      jpeg: (w: number, h: number) => {
        this.asked.push(`JPEG ${w} × ${h}`);
        return Promise.resolve(jpegHeader(w, h));
      },
      close: () => undefined,
    });
  }
}

/**
 * pdf.js, faked: a document of `pages` pages, each drawn a flat colour of
 * its own at the size asked. What it was asked to draw is what the host
 * decided.
 */
class FakePdf implements PdfReader {
  pages = 2;
  refusal: Error | undefined;
  asked: string[] = [];
  closed = 0;

  open(): Promise<PdfDocument> {
    if (this.refusal) return Promise.reject(this.refusal);
    const pages = this.pages;
    return Promise.resolve({
      pages,
      page: (number: number, side: number) => {
        this.asked.push(`page ${number} at ${side}`);
        // A landscape A-size page: √2 to 1.
        const [width, height] = [side, Math.round(side / Math.SQRT2)];
        return Promise.resolve({
          width,
          height,
          pixels: (w: number, h: number) => {
            const data = new Uint8ClampedArray(w * h * 4);
            for (let i = 0; i < w * h; i += 1) data.set([number * 60, 20, 200, 255], i * 4);
            return data;
          },
          jpeg: (w: number, h: number) => Promise.resolve(jpegHeader(w, h)),
          close: () => undefined,
        });
      },
      close: () => {
        this.closed += 1;
      },
    });
  }
}

class FakeHost implements HostServices {
  readonly autosave = new FakeAutosave();
  readonly files = new FakeFiles();
  readonly settings = new FakeSettings();
  readonly pictures = new FakeDecoder();
  readonly pdf = new FakePdf();
  themes: Theme[] = [];
  confirmAnswer = true;
  confirmations: string[] = [];
  reloads = 0;
  counted: CountedEvent[] = [];
  count = (event: CountedEvent) => void this.counted.push(event);

  applyTheme(theme: Theme): void {
    this.themes.push(theme);
  }

  reload(): void {
    this.reloads += 1;
  }

  confirm(message: string): boolean {
    this.confirmations.push(message);
    return this.confirmAnswer;
  }
}

/** The app with everything around it faked; with `files`, those in place of the fake ones. */
function harness(files?: FileAccess) {
  const scheduled: (() => void)[] = [];
  const host = new FakeHost();
  if (files) Object.assign(host, { files });
  const engine = new CadEngine();
  engine.resize(800, 600);
  /** Pending timers: the test fires them instead of the clock. */
  const timers: { callback: () => void; ms: number }[] = [];
  const app = new CadApp(engine, {
    schedule: (callback) => scheduled.push(callback),
    host,
    timer: (callback, ms) => {
      const timer = { callback, ms };
      timers.push(timer);
      return () => timers.splice(timers.indexOf(timer), 1);
    },
  });
  /** Runs queued frames after letting pending promises settle. */
  const tick = async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
    scheduled.splice(0).forEach((callback) => callback());
  };
  /** Fires every pending timer, as if the time had passed. */
  /** Fires every pending timer, and what those schedule, as if the time had passed. */
  const elapse = async () => {
    for (let round = 0; round < 100 && timers.length > 0; round += 1) {
      timers.splice(0).forEach((timer) => timer.callback());
      await tick();
    }
    await tick();
  };
  const decode = (record: AutosaveRecord | undefined) =>
    record ? new TextDecoder().decode(record.bytes) : undefined;
  const enter = (...lines: string[]) => lines.forEach((line) => app.submitText(line));
  const segmentCount = () => engine.readScene((frame) => frame.segments.length / 4);
  return { app, engine, host, tick, elapse, timers, scheduled, enter, segmentCount, decode };
}

// DESIGN §25, ADR-0019: the drawing is kept in the browser and offered back.
describe("autosave and recovery", () => {
  test("a pause after a change keeps the drawing once, as unexported", async () => {
    const { app, host, tick, elapse, timers, enter, decode } = harness();
    await tick();
    expect(timers).toHaveLength(0);
    enter("L", "0,0", "100,50", "");
    await tick();
    expect(timers).toHaveLength(1);
    expect(timers[0]?.ms).toBe(AUTOSAVE_DELAY_MS);
    expect(host.autosave.saves).toBe(0);

    // Another change before the pause ends restarts it: still one timer.
    enter("C", "10,10", "5");
    await tick();
    expect(timers).toHaveLength(1);
    await elapse();
    expect(host.autosave.saves).toBe(1);
    const record = host.autosave.record;
    expect(record?.exported).toBe(false);
    expect(record?.name).toBeUndefined();
    expect(decode(record)).toContain("CIRCLE");
    expect(app.ui.getSnapshot().unsavedChanges).toBe(true);

    // Nothing changed since: a redraw schedules nothing more.
    app.loop.invalidate(1);
    await tick();
    expect(timers).toHaveLength(0);
  });

  // ADR-0042 §4: an image's picture is copied into the DXF, so the
  // autosave keeps it, and a reload brings it back whole.
  test("an image and its picture are kept through the autosave and a reload", async () => {
    const fixture = await readFile(
      new URL("../../../test-data/dxf/valid/image-embedded.dxf", import.meta.url),
    );
    const first = harness();
    first.host.files.fileToPick = { name: "pattern.dxf", bytes: new Uint8Array(fixture) };
    first.enter("OPEN");
    await first.tick();
    first.enter("L", "0,0", "10,10", "");
    await first.tick();
    await first.elapse();
    const kept = first.decode(first.host.autosave.record) ?? "";
    expect(kept).toContain("\nIMAGE\n");
    expect(kept).toContain("CADSLATE_IMAGES");

    const second = harness();
    const { record } = first.host.autosave;
    second.host.autosave.leftBehind = record ? [record] : [];
    await second.app.start();
    second.app.recover();
    await second.tick();
    const images = second.engine.readScene((frame) => (frame.images?.length ?? 0) / 6);
    expect(images).toBe(1);
    // The picture is there, not missing: its bytes, a PNG.
    const sources = second.engine.readScene((frame) => Array.from(frame.imageSources ?? []));
    expect(sources).toHaveLength(6);
    const bytes = second.engine.readScene((frame) => frame.imageBytes?.(sources[0] ?? 0));
    expect(Array.from(bytes?.slice(0, 4) ?? [])).toEqual([0x89, 0x50, 0x4e, 0x47]);
  });

  test("exporting keeps the drawing as exported, so a reload has nothing to recover", async () => {
    const { host, tick, elapse, enter, decode } = harness();
    enter("L", "0,0", "100,50", "", "DXFOUT");
    await tick();
    expect(host.files.saved).toHaveLength(1);
    expect(host.autosave.record?.exported).toBe(true);
    expect(decode(host.autosave.record)).toBe(host.files.saved[0]?.text);
    // The pending autosave was cancelled by the export.
    await elapse();
    expect(host.autosave.saves).toBe(1);
  });

  test("a kept drawing is offered on start and recovered as a normal open", async () => {
    const { app, host, tick, enter, segmentCount } = harness();
    host.autosave.leftBehind = [
      {
        name: "plan.dxf",
        bytes: encode(cleanFile),
        savedAt: 1_700_000_000_000,
        exported: false,
      },
    ];
    await app.start();
    expect(app.ui.getSnapshot().recovery).toEqual({
      name: "plan.dxf",
      savedAt: 1_700_000_000_000,
      partWaits: false,
    });
    expect(segmentCount()).toBe(0);

    app.recover();
    await tick();
    expect(app.ui.getSnapshot().recovery).toBeUndefined();
    expect(segmentCount()).toBe(1);
    expect(app.ui.getSnapshot().documentName).toBe("plan.dxf");
    // Still unexported: a reload would offer it again.
    expect(host.autosave.record?.exported).toBe(false);

    enter("L", "0,0", "1,1", "");
    await tick();
    expect(app.ui.getSnapshot().unsavedChanges).toBe(true);
  });

  test("recovering asks before it replaces what was drawn under the offer (#578)", async () => {
    const { app, host, tick, enter, segmentCount, engine } = harness();
    const circles = () => engine.readScene((frame) => frame.arcs.length / 5);
    host.autosave.leftBehind = [
      {
        name: "plan.dxf",
        bytes: encode(cleanFile),
        savedAt: 1,
        exported: false,
      },
    ];
    await app.start();
    enter("C", "10,10", "5");
    await tick();
    host.confirmAnswer = false;
    app.recover();
    await tick();
    expect(host.confirmations).toEqual([DISCARD_CHANGES_MESSAGE]);
    expect([circles(), segmentCount()]).toEqual([1, 0]);
    // The offer stays, to be answered later.
    expect(app.ui.getSnapshot().recovery?.name).toBe("plan.dxf");

    host.confirmAnswer = true;
    app.recover();
    await tick();
    expect([circles(), segmentCount()]).toEqual([0, 1]);
    expect(app.ui.getSnapshot().recovery).toBeUndefined();

    // Recovered, it is unsaved: opening another asks too.
    enter("OPEN");
    await tick();
    expect(host.confirmations).toHaveLength(3);
  });

  test("a kept drawing can be declined, which frees the slot", async () => {
    const { app, host } = harness();
    host.autosave.leftBehind = [
      {
        name: undefined,
        bytes: encode(cleanFile),
        savedAt: 1,
        exported: false,
      },
    ];
    await app.start();
    expect(app.ui.getSnapshot().recovery).toBeDefined();
    app.discardRecovery();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(app.ui.getSnapshot().recovery).toBeUndefined();
    expect(host.autosave.leftBehind).toEqual([]);
  });

  test("discarding the offer leaves what was drawn under it kept (#577)", async () => {
    const { app, host, tick, elapse, enter, decode } = harness();
    host.autosave.leftBehind = [
      { name: "old.dxf", bytes: encode(cleanFile), savedAt: 1, exported: false },
    ];
    await app.start();
    enter("C", "10,10", "5");
    await tick();
    await elapse();
    app.discardRecovery();
    await tick();
    expect(host.autosave.leftBehind).toEqual([]);
    expect(host.autosave.record?.exported).toBe(false);
    expect(decode(host.autosave.record)).toContain("AcDbCircle");
  });

  test("drawings left behind by several tabs are offered one after another (#579)", async () => {
    const { app, host, tick, segmentCount } = harness();
    const left = (name: string) => ({
      name,
      bytes: encode(cleanFile),
      savedAt: 1,
      exported: false,
    });
    host.autosave.leftBehind = [left("a.dxf"), left("b.dxf"), left("c.dxf")];
    await app.start();
    app.discardRecovery();
    await tick();
    expect(app.ui.getSnapshot().recovery?.name).toBe("b.dxf");
    app.recover();
    await tick();
    // Recovered, it is this tab's; the other waits for the next start.
    expect(segmentCount()).toBe(1);
    expect(host.autosave.record?.name).toBe("b.dxf");
    expect(app.ui.getSnapshot().recovery).toBeUndefined();
    expect(host.autosave.leftBehind.map((record) => record.name)).toEqual(["c.dxf"]);
  });

  test("opening a file keeps it as this tab's drawing, held by a file", async () => {
    const { host, tick, enter } = harness();
    enter("L", "0,0", "10,0", "");
    host.files.fileToPick = { name: "plan.dxf", bytes: encode(cleanFile) };
    enter("OPEN");
    await tick();
    await tick();
    expect(host.autosave.record).toMatchObject({ name: "plan.dxf", exported: true });
  });
});

describe("CadApp", () => {
  test("typed input reaches the engine and the UI store follows at once", async () => {
    const { app, tick } = harness();
    app.submitText("L");
    // Before any frame: the next keystroke must already know the prompt.
    expect(app.ui.getSnapshot()).toMatchObject({ prompt: "Specify first point:", command: "LINE" });
    expect(app.ui.getSnapshot().log).toEqual(["Command: L"]);
    await tick();
    expect(app.ui.getSnapshot().log).toEqual(["Command: L"]);
  });

  test("draws only while a renderer is attached, and only when something is dirty", async () => {
    const { app, tick, scheduled } = harness();
    const render = vi.fn();
    const detach = app.setRenderer(render);
    await tick();
    expect(render).toHaveBeenCalledTimes(1);

    await tick();
    expect(scheduled).toHaveLength(0);
    expect(render).toHaveBeenCalledTimes(1);

    app.submitText("L");
    await tick();
    expect(render).toHaveBeenCalledTimes(2);

    detach();
    app.submitText("0,0");
    await tick();
    expect(render).toHaveBeenCalledTimes(2);
  });

  test("keys and history go through the engine", async () => {
    const { app, tick } = harness();
    app.submitText("L");
    app.key(KeyAction.Escape);
    await tick();
    expect(app.ui.getSnapshot().prompt).toBe("Command:");
    expect(app.historyPrevious()).toBe("L");
    expect(app.historyNext()).toBe("");
  });

  test("a pointer at rest acquires a snap point for tracking (#220)", async () => {
    const { app, tick, timers, enter } = harness();
    enter("L", "0,0", "100,0", "", "L");
    app.key(KeyAction.ToggleOtrack);
    await tick();
    const rests = () => timers.filter((timer) => timer.ms === POINTER_REST_MS);
    // Two moves: one rest timed, the later one's.
    app.loop.queuePointerMove({ x: 480, y: 300, modifiers: 0 });
    await tick();
    app.loop.queuePointerMove({ x: 500, y: 300, modifiers: 0 });
    await tick();
    expect(rests()).toHaveLength(1);
    rests()[0]?.callback();
    await tick();
    // Away along the line's direction: tracking from the acquired end.
    app.loop.queuePointerMove({ x: 600, y: 303, modifiers: 0 });
    await tick();
    expect(app.ui.getSnapshot().tracking).toBe("Tracking: 100.0000 < 0°");
    expect(app.ui.getSnapshot().cursor).toEqual([200, 0]);
  });

  test("a queued pointer move is delivered before typed input", async () => {
    const { app, tick } = harness();
    app.loop.queuePointerMove({ x: 410, y: 280, modifiers: 0 });
    app.submitText("L");
    await tick();
    expect(app.ui.getSnapshot().cursor).toEqual([10, 20]);
  });
});

describe("export", () => {
  test("DXFOUT offers the drawing as a download and clears the unsaved flag", async () => {
    const { app, host, tick, enter } = harness();
    enter("L", "0,0", "100,50", "");
    await tick();
    expect(app.ui.getSnapshot().unsavedChanges).toBe(true);

    enter("DXFOUT");
    await tick();

    expect(host.files.saved).toHaveLength(1);
    const [file] = host.files.saved;
    expect(file).toMatchObject({ name: "drawing.dxf", mimeType: "application/dxf" });
    expect(file?.text).toContain("$ACADVER\n  1\nAC1015\n");
    expect(file?.text).toContain("AcDbLine\n 10\n0.0\n 20\n0.0\n 30\n0.0\n 11\n100.0\n 21\n50.0\n");
    expect(file?.text.endsWith("  0\nEOF\n")).toBe(true);
    expect(app.ui.getSnapshot().unsavedChanges).toBe(false);
    expect(app.ui.getSnapshot().log.at(-1)).toBe("Drawing exported as DXF.");
    expect(host.confirmations).toEqual([]);
  });

  // #358: a DXF is saved in its code page as the engine wrote it; decoded
  // as UTF-8 on the way, its `—` and `²` became U+FFFD in the file.
  test("a DXF is saved as the engine's bytes, its text in Windows-1252", async () => {
    const { host, tick, enter } = harness();
    enter("TEXT", "0,0", "2.5", "0", "Ø12 — 2 m²");
    await tick();
    enter("DXFOUT");
    await tick();
    const [file] = host.files.saved;
    const bytes = [...(file?.bytes ?? [])];
    const line = [0xd8, 0x31, 0x32, 0x20, 0x97, 0x20, 0x32, 0x20, 0x6d, 0xb2];
    const at = bytes.findIndex((_, i) => line.every((b, k) => bytes[i + k] === b));
    expect(at).toBeGreaterThan(0);
    expect(bytes).not.toContain(0xef);
    expect(file?.text).toContain("Ø12 — 2 m²");
  });

  test("the save shortcut exports too", async () => {
    const { app, host, tick } = harness();
    app.key(KeyAction.Save);
    await tick();
    expect(host.files.saved).toHaveLength(1);
  });
});

// DESIGN §25.3: where the browser can write back to a file, SAVE does; elsewhere, a download.
describe("saving to a file", () => {
  test("a file that cannot be opened is not the drawing's file, and the kept drawing stays unexported (#406)", async () => {
    const { app, host, tick, enter, segmentCount } = harness();
    host.files.writesBack = true;
    enter("L", "0,0", "10,0", "");
    await tick();
    host.confirmAnswer = true;
    host.files.fileToPick = {
      name: "bad.dxf",
      bytes: encode("not a drawing"),
      target: { name: "bad.dxf" },
    };
    enter("OPEN");
    await tick();
    await tick();
    expect(app.ui.getSnapshot().log.at(-1)).toMatch(/^Cannot open bad\.dxf/);
    expect(segmentCount()).toBe(1);
    expect(app.ui.getSnapshot()).toMatchObject({ documentName: undefined, unsavedChanges: true });
    expect(host.autosave.record?.exported).not.toBe(true);

    // Saved, it asks where: the file that could not be read is untouched.
    enter("SAVE");
    await tick();
    expect(host.files.written.map((write) => write.name)).not.toContain("bad.dxf");
    expect(host.files.saved.map((save) => save.name)).toEqual(["drawing.dxf"]);
  });

  test("a file the browser refuses to write is said in the log, and the drawing stays unsaved (#410)", async () => {
    const { app, host, tick, enter } = harness();
    host.files.writesBack = true;
    host.files.fileToPick = {
      name: "plan.dxf",
      bytes: encode(cleanFile),
      target: { name: "plan.dxf" },
    };
    enter("OPEN");
    await tick();
    enter("L", "0,0", "10,0", "");
    await tick();
    const log = () => app.ui.getSnapshot().log;

    host.files.refusal = new DOMException("disk full", "QuotaExceededError");
    const traced = vi.spyOn(console, "error").mockImplementation(() => undefined);
    for (const command of ["DXFOUT", "SAVE"]) {
      enter(command);
      await tick();
      await tick();
      expect(log().at(-1), command).toBe("The drawing was not saved: disk full.");
      expect(app.ui.getSnapshot().unsavedChanges, command).toBe(true);
    }
    expect(host.files.written).toHaveLength(0);

    host.files.refusal = new DOMException("The request is not allowed.", "NotAllowedError");
    enter("PLOT", "A3", "E", "1:2", "Y", "M");
    await tick();
    await tick();
    expect(log().at(-1)).toBe("The plot was not saved: The request is not allowed.");
    // Each refusal also keeps its trace in the console.
    expect(traced).toHaveBeenCalledTimes(3);
    traced.mockRestore();

    // The browser writes again: so does SAVE.
    host.files.refusal = undefined;
    enter("SAVE");
    await tick();
    expect(host.files.written.map((write) => write.name)).toEqual(["plan.dxf"]);
    expect(app.ui.getSnapshot().unsavedChanges).toBe(false);
  });

  test("with write-back: OPEN keeps the file, SAVE writes to it, SAVEAS asks and switches", async () => {
    const { app, host, tick, enter } = harness();
    host.files.writesBack = true;
    host.files.fileToPick = {
      name: "plan.dxf",
      bytes: encode(cleanFile),
      target: { name: "plan.dxf" },
    };
    enter("OPEN");
    await tick();
    enter("L", "0,0", "10,0", "");
    await tick();
    expect(app.ui.getSnapshot()).toMatchObject({ documentName: "plan.dxf", unsavedChanges: true });

    enter("SAVE");
    await tick();
    expect(host.files.written.map((write) => write.name)).toEqual(["plan.dxf"]);
    expect(host.files.saved).toHaveLength(0);
    expect(host.files.written[0]?.text).toContain("AcDbLine");
    expect(app.ui.getSnapshot().unsavedChanges).toBe(false);
    expect(host.autosave.record).toMatchObject({ name: "plan.dxf", exported: true });

    // SAVEAS asks the format (Enter keeps it) and where, even with a file,
    // and the new file is the one from then on.
    enter("C", "5,5", "1", "SAVEAS", "");
    await tick();
    expect(host.files.saved.map((save) => save.name)).toEqual(["plan.dxf"]);
    host.files.saved = [];
    enter("L", "0,1", "10,1", "", "SAVE");
    await tick();
    expect(host.files.written).toHaveLength(2);
    expect(host.files.saved).toHaveLength(0);
  });

  test("with write-back but no file yet, SAVE asks once and then writes back", async () => {
    const { app, host, tick, enter } = harness();
    host.files.writesBack = true;
    enter("L", "0,0", "10,0", "", "SAVE");
    await tick();
    expect(host.files.saved.map((save) => save.name)).toEqual(["drawing.dxf"]);
    expect(app.ui.getSnapshot().documentName).toBe("drawing.dxf");
    enter("L", "0,1", "10,1", "", "SAVE");
    await tick();
    expect(host.files.saved).toHaveLength(1);
    expect(host.files.written.map((write) => write.name)).toEqual(["drawing.dxf"]);
  });

  // The write takes a while: a large file, a network drive, a permission prompt.
  test("what is drawn while a file is being written stays unsaved, and is kept (#574)", async () => {
    for (const saveAs of [false, true]) {
      const { app, host, tick, elapse, enter, decode } = harness();
      host.files.writesBack = true;
      enter("C", "5,5", "1", "SAVE");
      await tick();
      enter("C", "5,5", "2");
      await tick();
      let release = () => {};
      host.files.held = new Promise((resolve) => (release = resolve));
      enter(...(saveAs ? ["SAVEAS", ""] : ["SAVE"]));
      await tick();
      enter("L", "3,3", "123.25,4", "");
      await tick();
      release();
      await tick();
      await tick();
      await elapse();
      const written = saveAs ? host.files.saved.at(-1) : host.files.written.at(-1);
      expect(written?.text).toContain("AcDbCircle");
      expect(written?.text).not.toContain("123.25");
      expect(app.ui.getSnapshot().unsavedChanges).toBe(true);
      expect(host.autosave.record?.exported).toBe(false);
      expect(decode(host.autosave.record)).toContain("123.25");
    }
  });

  test("a save that ends after a later one does not take the drawing back to its file (#574)", async () => {
    const { app, host, tick, enter } = harness();
    host.files.writesBack = true;
    host.files.fileToPick = {
      name: "A.dxf",
      bytes: encode(cleanFile),
      target: { name: "A.dxf" },
    };
    enter("OPEN");
    await tick();
    let release = () => {};
    host.files.held = new Promise((resolve) => (release = resolve));
    enter("C", "5,5", "1", "SAVE");
    await tick();
    expect(host.files.written.map((write) => write.name)).toEqual(["A.dxf"]);

    // Saved to B, which is written at once, while A is still being written.
    host.files.held = undefined;
    host.files.nameChosen = "B.dxf";
    enter("C", "5,5", "123.25", "SAVEAS", "");
    await tick();
    await tick();
    const saved = { documentName: "B.dxf", unsavedChanges: false };
    expect(app.ui.getSnapshot()).toMatchObject(saved);
    release();
    await tick();
    await tick();
    expect(app.ui.getSnapshot()).toMatchObject(saved);

    enter("C", "5,5", "3", "SAVE");
    await tick();
    expect(host.files.written.map((write) => write.name)).toEqual(["A.dxf", "B.dxf"]);
  });

  test("SAVE waits for the SAVEAS before it, and writes to the file that one chose (#574)", async () => {
    const { app, host, tick, enter } = harness();
    host.files.writesBack = true;
    host.files.fileToPick = {
      name: "A.dxf",
      bytes: encode(cleanFile),
      target: { name: "A.dxf" },
    };
    enter("OPEN");
    await tick();
    let release = () => {};
    host.files.held = new Promise((resolve) => (release = resolve));
    host.files.nameChosen = "B.dxf";
    enter("C", "5,5", "1", "SAVEAS", "");
    await tick();
    // Two of them: each waits for the one before.
    enter("C", "5,5", "123.25", "SAVE", "SAVE");
    await tick();
    expect(host.files.written).toHaveLength(0);
    host.files.held = undefined;
    release();
    await tick();
    await tick();
    expect(host.files.written.map((write) => write.name)).toEqual(["B.dxf", "B.dxf"]);
    expect(host.files.written[0]?.text).toContain("123.25");
    expect(app.ui.getSnapshot()).toMatchObject({ documentName: "B.dxf", unsavedChanges: false });
  });

  test("a SAVE that waited for another writes nothing of the drawing opened meanwhile (#574)", async () => {
    const { app, host, tick, enter } = harness();
    host.files.writesBack = true;
    let release = () => {};
    host.files.held = new Promise((resolve) => (release = resolve));
    enter("L", "0,0", "10,0", "", "SAVE");
    await tick();
    enter("SAVE", "NEW");
    await tick();
    release();
    await tick();
    await tick();
    expect(host.files.saved).toHaveLength(1);
    expect(host.files.written).toHaveLength(0);
    expect(app.ui.getSnapshot().documentName).toBeUndefined();
  });

  test("writes to one file are done in the order they were asked for (#574)", async () => {
    /** A file on a slow drive: what it holds is what was closed last. */
    const file = { holds: "", closing: [] as (() => void)[] };
    const handle = (): FileSystemFileHandle => {
      let content = "";
      const writable = {
        write: (text: string) => void (content = text),
        close: () =>
          new Promise<void>((resolve) =>
            file.closing.push(() => {
              file.holds = content;
              resolve();
            }),
          ),
      };
      return {
        name: "A.dxf",
        file,
        isSameEntry: (other: { file?: unknown }) => Promise.resolve(other.file === file),
        queryPermission: () => Promise.resolve("granted"),
        createWritable: () => Promise.resolve(writable),
      } as unknown as FileSystemFileHandle;
    };
    const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
    const older = fileSystemAccessFiles.write({ name: "A.dxf", handle: handle() }, "older", "dxf");
    // The same file, chosen in a dialog: another handle on it.
    vi.stubGlobal("window", { showSaveFilePicker: () => Promise.resolve(handle()) });
    const newer = fileSystemAccessFiles.saveAs("A.dxf", "newer", "application/dxf");
    await settle();
    expect(file.closing).toHaveLength(1);
    file.closing.shift()?.();
    await settle();
    expect(file.holds).toBe("older");
    file.closing.shift()?.();
    await Promise.all([older, newer]);
    expect(file.holds).toBe("newer");
    vi.unstubAllGlobals();
  });

  test("whether a file may be written is asked before its turn to be written comes (#574)", async () => {
    let close = () => {};
    let asked = 0;
    const file = {};
    const handle = (answer: PermissionState): FileSystemFileHandle =>
      ({
        name: "A.dxf",
        file,
        isSameEntry: (other: { file?: unknown }) => Promise.resolve(other.file === file),
        queryPermission: () => Promise.resolve("prompt"),
        requestPermission: () => {
          asked += 1;
          return Promise.resolve(answer);
        },
        createWritable: () =>
          Promise.resolve({
            write: () => undefined,
            close: () => new Promise<void>((resolve) => (close = resolve)),
          }),
      }) as unknown as FileSystemFileHandle;
    const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
    const write = (answer: PermissionState) =>
      fileSystemAccessFiles.write({ name: "A.dxf", handle: handle(answer) }, "drawing", "dxf");
    const slow = write("granted");
    await settle();
    const next = write("granted");
    await settle();
    expect(asked).toBe(2);
    // One the user says no to is known at once: a picker can still be shown.
    expect(await write("denied")).toBe(false);
    close();
    expect(await slow).toBe(true);
    await settle();
    close();
    expect(await next).toBe(true);
  });

  test("a SAVE asks where at once, while another drawing is still being written (#574)", async () => {
    const { app, host, tick, enter } = harness();
    host.files.writesBack = true;
    host.files.fileToPick = {
      name: "A.dxf",
      bytes: encode(cleanFile),
      target: { name: "A.dxf" },
    };
    enter("OPEN");
    await tick();
    let release = () => {};
    host.files.held = new Promise((resolve) => (release = resolve));
    enter("C", "5,5", "1", "SAVE");
    await tick();
    expect(host.files.written).toHaveLength(1);

    enter("NEW");
    await tick();
    host.files.held = undefined;
    host.files.nameChosen = "B.dxf";
    enter("C", "5,5", "123.25", "SAVE");
    await tick();
    expect(host.files.saved).toHaveLength(1);
    const saved = { documentName: "B.dxf", unsavedChanges: false };
    expect(app.ui.getSnapshot()).toMatchObject(saved);
    release();
    await tick();
    expect(app.ui.getSnapshot()).toMatchObject(saved);
  });

  test("a save the browser wants a click for is offered again, once (#574)", async () => {
    const tooLate = () => new DOMException("Must be handling a user gesture.", "SecurityError");
    const { app, host, tick, enter } = harness();
    const asks = () => app.ui.getSnapshot().saveAgain;
    host.files.writesBack = true;
    // This SAVE waited for the one before it, and the browser wants to ask
    // whether the file that one chose may be written again.
    let release = () => {};
    host.files.held = new Promise((resolve) => (release = resolve));
    enter("C", "5,5", "1", "SAVE");
    await tick();
    enter("SAVE");
    await tick();
    expect(host.files.asked).toBe(1);
    host.files.held = undefined;
    vi.spyOn(host.files, "write").mockRejectedValueOnce(tooLate());
    release();
    await tick();
    await tick();
    expect(asks()).toBe(true);

    // With the click, it goes where it was going.
    enter("C", "5,5", "123.25");
    app.saveAgain();
    expect(asks()).toBe(false);
    await tick();
    expect(host.files.written.at(-1)?.text).toContain("123.25");
    expect(app.ui.getSnapshot().unsavedChanges).toBe(false);

    // Refused with one too, the log says why and nothing is asked again.
    const errors = vi.spyOn(console, "error").mockImplementation(() => undefined);
    host.files.refusal = tooLate();
    enter("C", "5,5", "2", "SAVE");
    await tick();
    expect(asks()).toBe(true);
    expect(errors).not.toHaveBeenCalled();
    app.saveAgain();
    await tick();
    expect(asks()).toBe(false);
    expect(errors).toHaveBeenCalledTimes(1);
    expect(app.ui.getSnapshot().log.at(-1)).toContain("Must be handling a user gesture.");
    expect(app.ui.getSnapshot().unsavedChanges).toBe(true);
    errors.mockRestore();

    // Let go, or another drawing opened: nothing is left to save again.
    enter("SAVE");
    await tick();
    app.cancelSaveAgain();
    expect(asks()).toBe(false);
    enter("SAVE");
    await tick();
    expect(asks()).toBe(true);
    enter("NEW");
    await tick();
    expect(asks()).toBe(false);
    host.files.refusal = undefined;
    const before = host.files.written.length + host.files.saved.length;
    app.saveAgain();
    await tick();
    expect(host.files.written.length + host.files.saved.length).toBe(before);
  });

  describe("what a file would lose is asked about before that drawing is written (#574)", () => {
    const tooLate = () => new DOMException("Must be handling a user gesture.", "SecurityError");
    const warned = (app: CadApp) => app.ui.getSnapshot().exportWarning;
    const IMAGES = (count: number) =>
      expect.stringMatching(new RegExp(`^${count} images? (is|are) not written`)) as string;
    const STYLE = expect.stringMatching(/^The current multileader style "NOTES" is not kept/);

    /** A drawing asked to be saved as a DWG, which holds no images, and how to put one in it. */
    async function drawn() {
      const given = harness();
      const { app, host, tick, enter } = given;
      host.files.writesBack = true;
      host.files.nameChosen = "A.dwg";
      enter("L", "0,0", "10,0", "");
      const attach = async () => {
        host.files.fileToPick = { name: "photo.jpg", bytes: new Uint8Array([0xff, 0xd8]) };
        enter("IAT");
        await tick();
        enter("0,0", "", "");
        expect(app.ui.getSnapshot().log.at(-1)).toContain("Attached");
      };
      const written = () => host.files.written.length + host.files.saved.length;
      return { ...given, attach, written };
    }

    test("a loss drawn between the question and the click is warned of, and nothing is written yet", async () => {
      const { app, host, tick, enter, attach, written } = await drawn();
      host.files.refusal = tooLate();
      enter("SAVEAS", "DWG2000");
      await tick();
      expect(app.ui.getSnapshot().saveAgain).toBe(true);
      host.files.refusal = undefined;
      await attach();

      app.saveAgain();
      await tick();
      expect(written()).toBe(0);
      expect(app.ui.getSnapshot().saveAgain).toBe(false);
      expect(warned(app)).toEqual([IMAGES(1)]);
      expect(app.ui.getSnapshot().unsavedChanges).toBe(true);

      app.exportAnyway();
      await tick();
      expect(written()).toBe(1);
      expect(app.ui.getSnapshot()).toMatchObject({ documentName: "A.dwg", unsavedChanges: false });
      expect(warned(app)).toBeUndefined();
    });

    test("the losses gone ahead with are not asked about again by the click, but one more is", async () => {
      const { app, host, tick, enter, attach, written } = await drawn();
      await attach();
      host.files.refusal = tooLate();
      const again = async () => {
        enter("SAVEAS", "DWG2000");
        await tick();
        expect(warned(app)).toEqual([IMAGES(1)]);
        app.exportAnyway();
        await tick();
        expect(app.ui.getSnapshot().saveAgain).toBe(true);
      };
      await again();
      host.files.refusal = undefined;
      app.saveAgain();
      await tick();
      expect(warned(app)).toBeUndefined();
      expect(written()).toBe(1);

      host.files.refusal = tooLate();
      await again();
      host.files.refusal = undefined;
      enter("MLEADERSTYLE", "N", "NOTES", "");
      app.saveAgain();
      await tick();
      expect(written()).toBe(1);
      expect(warned(app)).toEqual([STYLE, IMAGES(1)]);
      app.cancelExport();
      app.exportAnyway();
      await tick();
      expect(written()).toBe(1);
    });

    test("a loss drawn while the warning is up is warned of before the file is written", async () => {
      const { app, tick, enter, attach, written } = await drawn();
      await attach();
      enter("SAVEAS", "DWG2000");
      await tick();
      await attach();
      app.exportAnyway();
      await tick();
      expect(written()).toBe(0);
      expect(warned(app)).toEqual([IMAGES(2)]);
      app.exportAnyway();
      await tick();
      expect(written()).toBe(1);
    });

    test("the warning goes with the drawing it was of", async () => {
      const { app, tick, enter, attach, written } = await drawn();
      await attach();
      enter("SAVEAS", "DWG2000");
      await tick();
      expect(warned(app)).toBeDefined();
      enter("NEW");
      await tick();
      expect(warned(app)).toBeUndefined();
      app.exportAnyway();
      await tick();
      expect(written()).toBe(0);
    });
  });

  test("a file the browser may not write is not asked about twice: the click shows the picker (#574)", async () => {
    const { app, host, tick, enter } = harness();
    host.files.writesBack = true;
    host.files.fileToPick = {
      name: "A.dxf",
      bytes: encode(cleanFile),
      target: { name: "A.dxf" },
    };
    enter("OPEN");
    await tick();
    const write = vi.spyOn(host.files, "write").mockResolvedValue(false);
    vi.spyOn(host.files, "saveAs").mockRejectedValueOnce(new DOMException("", "SecurityError"));
    enter("C", "5,5", "1", "SAVE");
    await tick();
    expect(app.ui.getSnapshot().saveAgain).toBe(true);
    host.files.nameChosen = "B.dxf";
    app.saveAgain();
    await tick();
    expect(write).toHaveBeenCalledTimes(1);
    expect(app.ui.getSnapshot()).toMatchObject({ documentName: "B.dxf", unsavedChanges: false });
  });

  test("a drawing opened while another is being written does not take its name or file (#574)", async () => {
    const { app, host, tick, enter } = harness();
    host.files.writesBack = true;
    enter("L", "0,0", "10,0", "");
    await tick();
    let release = () => {};
    host.files.held = new Promise((resolve) => (release = resolve));
    enter("SAVE");
    await tick();
    enter("NEW");
    await tick();
    host.files.held = undefined;
    release();
    await tick();
    expect(app.ui.getSnapshot()).toMatchObject({ documentName: undefined, unsavedChanges: false });
    enter("C", "5,5", "1", "SAVE");
    await tick();
    expect(host.files.written).toHaveLength(0);
    expect(host.files.saved).toHaveLength(2);
  });

  // What the browser keeps is DXF, whatever the drawing's own file is.
  test("a recovered DWG is written back to its file as a DWG, once the user is warned of what it lacks (#575)", async () => {
    const fixture = await readFile(
      new URL("../../../test-data/dwg/valid/crafted-mline-entity.AC1015.dwg", import.meta.url),
    );
    const first = harness();
    first.host.files.fileToPick = { name: "house.dwg", bytes: new Uint8Array(fixture) };
    first.enter("OPEN");
    await first.tick();
    first.enter("L", "0,0", "10,10", "");
    await first.tick();
    await first.elapse();
    const kept = first.host.autosave.record;
    expect(kept).toMatchObject({ name: "house.dwg", format: "dwg2000", exported: false });
    if (!kept) return;

    const handle = { name: "house.dwg" } as unknown as FileSystemFileHandle;
    const { app, host, tick, enter } = harness();
    host.files.writesBack = true;
    host.autosave.leftBehind = [{ ...kept, handle }];
    await app.start();
    app.recover();
    await tick();
    expect(app.ui.getSnapshot()).toMatchObject({
      documentName: "house.dwg",
      documentFormat: "dwg2000",
      // No file holds what was recovered.
      unsavedChanges: true,
    });
    enter("SAVE");
    await tick();
    expect(host.files.written).toHaveLength(0);
    expect(app.ui.getSnapshot().exportWarning?.join()).toContain("MLINE");
    app.exportAnyway();
    await tick();
    expect(host.files.written.map((write) => write.name)).toEqual(["house.dwg"]);
    expect(signature(host.files.written[0]?.bytes)).toBe("AC1015");
    expect(app.ui.getSnapshot().unsavedChanges).toBe(false);
  });

  test("a kept drawing that cannot be read changes nothing: not the drawing, its file, or the offer (#575)", async () => {
    const { app, host, tick, elapse, enter, segmentCount } = harness();
    host.files.writesBack = true;
    host.autosave.leftBehind = [
      {
        name: "B.dxf",
        handle: { name: "B.dxf" } as unknown as FileSystemFileHandle,
        format: "dxf",
        bytes: encode("not a drawing"),
        savedAt: 1,
        exported: false,
      },
    ];
    await app.start();
    host.files.fileToPick = {
      name: "A.dxf",
      bytes: encode(cleanFile),
      target: { name: "A.dxf" },
    };
    enter("OPEN");
    await tick();
    enter("C", "5,5", "123.25");
    await tick();
    app.recover();
    await tick();
    expect(app.ui.getSnapshot().log.at(-1)).toMatch(/^Cannot recover B\.dxf/);
    expect(app.ui.getSnapshot()).toMatchObject({
      documentName: "A.dxf",
      unsavedChanges: true,
      recovery: { name: "B.dxf" },
    });
    expect(segmentCount()).toBe(1);
    // What was drawn is not taken for kept: the autosave keeps it still.
    await elapse();
    expect(host.autosave.record).toMatchObject({ name: "A.dxf", exported: false });

    enter("SAVE");
    await tick();
    expect(host.files.written.map((write) => write.name)).toEqual(["A.dxf"]);
    expect(host.files.written[0]?.text).toContain("123.25");
    expect(app.ui.getSnapshot().unsavedChanges).toBe(false);
  });

  test("a record that does not say its format is not written into a file named as another (#575)", async () => {
    for (const [name, written] of [
      ["house.dwg", []],
      ["House.DXF", ["House.DXF"]],
    ] as const) {
      const { app, host, tick, enter } = harness();
      host.files.writesBack = true;
      host.autosave.leftBehind = [
        {
          name,
          handle: { name } as unknown as FileSystemFileHandle,
          bytes: encode(cleanFile),
          savedAt: 1,
          exported: false,
        },
      ];
      await app.start();
      app.recover();
      await tick();
      enter("SAVE");
      await tick();
      expect(host.files.written.map((write) => write.name)).toEqual(written);
    }
  });

  // The browser's own dialog, faked: it answers with the name the user typed.
  test("a format is not written into a file named as another's (#576)", async () => {
    const written: string[] = [];
    let typed = "";
    vi.stubGlobal("window", {
      showSaveFilePicker: () =>
        Promise.resolve({
          name: typed,
          createWritable: () =>
            Promise.resolve({
              write: () => void written.push(typed),
              close: () => Promise.resolve(),
            }),
        }),
    });
    try {
      const save = (name: string, format?: DocumentFormat) => {
        typed = name;
        return fileSystemAccessFiles.saveAs("plan", "…", "application/dxf", format);
      };
      await expect(save("plan.dwg", "dxf")).rejects.toThrow(/plan\.dwg is not a name for a DXF/);
      await expect(save("plan.DXF", "dwg2004")).rejects.toThrow(
        /plan\.DXF is not a name for a DWG/,
      );
      expect(written).toEqual([]);
      for (const [name, format] of [
        ["plan.dxf", "dxf"],
        ["plan.dwg", "dwg2007"],
        ["plan", "dxf"],
        ["plan.pdf", undefined],
      ] as const) {
        expect(await save(name, format)).toMatchObject({ name });
      }
      expect(written).toEqual(["plan.dxf", "plan.dwg", "plan", "plan.pdf"]);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  test("SAVE and WBLOCK write no DXF into a file named as a DWG (#576)", async () => {
    const written: string[] = [];
    let typed = "";
    const file = (name: string) =>
      ({
        name,
        getFile: () =>
          Promise.resolve({ name, arrayBuffer: () => Promise.resolve(encode(cleanFile).buffer) }),
        queryPermission: () => Promise.resolve("granted"),
        createWritable: () =>
          Promise.resolve({
            write: () => void written.push(name),
            close: () => Promise.resolve(),
          }),
      }) as unknown as FileSystemFileHandle;
    const suggested: (string | undefined)[] = [];
    vi.stubGlobal("window", {
      showOpenFilePicker: () => Promise.resolve([file("plan.dwg")]),
      showSaveFilePicker: (options: { suggestedName?: string }) => {
        suggested.push(options.suggestedName);
        return Promise.resolve(file(typed));
      },
    });
    const traced = vi.spyOn(console, "error").mockImplementation(() => undefined);
    try {
      const { app, tick, enter } = harness(fileSystemAccessFiles);
      const log = () => app.ui.getSnapshot().log.at(-1);
      // DXF by its bytes, whatever its name: its file is not written back.
      enter("OPEN");
      await tick();
      await tick();
      expect(app.engine.uiState().documentFormat).toBe("dxf");
      enter("C", "5,5", "1", "SAVE");
      typed = "plan.dxf";
      await tick();
      await tick();
      expect(suggested).toEqual(["plan.dxf"]);
      expect(written).toEqual(["plan.dxf"]);
      expect(app.ui.getSnapshot().documentName).toBe("plan.dxf");

      typed = "block.dwg";
      enter("SELECT", "ALL", "", "WBLOCK", "0,0", "block");
      await tick();
      await tick();
      expect(suggested).toEqual(["plan.dxf", "block.dxf"]);
      expect(log()).toMatch(/block\.dwg is not a name for a DXF/);
      expect(written).toEqual(["plan.dxf"]);
    } finally {
      traced.mockRestore();
      vi.unstubAllGlobals();
    }
  });

  // #585: the picker offered DWG to INSERT, which read DXF alone.
  test("INSERT is offered DXF and DWG, and takes either", async () => {
    const dwg = await readFile(
      new URL("../../../test-data/dwg/valid/ezdxf-r12-three-lines.AC1018.dwg", import.meta.url),
    );
    const offered: string[][] = [];
    vi.stubGlobal("window", {
      showOpenFilePicker: (options: { types: { accept: Record<string, string[]> }[] }) => {
        offered.push(options.types.flatMap((type) => Object.values(type.accept).flat()));
        const file = { name: "two.dwg", arrayBuffer: () => Promise.resolve(dwg) };
        return Promise.resolve([{ name: "two.dwg", getFile: () => Promise.resolve(file) }]);
      },
    });
    try {
      const { app, tick, enter } = harness(fileSystemAccessFiles);
      enter("INSERT", "~");
      await tick();
      await tick();
      expect(offered).toEqual([[".dxf", ".dwg"]]);
      expect(app.ui.getSnapshot().log.at(-1)).toBe('Block "two" made from two.dwg: 3 objects.');
      expect(app.ui.getSnapshot().prompt).toBe("Specify insertion point:");
    } finally {
      vi.unstubAllGlobals();
    }
  });

  test("a record whose name is not its file's is written to neither without asking (#575)", async () => {
    const { app, host, tick, enter } = harness();
    host.files.writesBack = true;
    host.autosave.leftBehind.push({
      name: "A.dxf",
      handle: { name: "B.dxf" } as unknown as FileSystemFileHandle,
      format: "dxf",
      bytes: encode(cleanFile),
      savedAt: 1,
      exported: false,
    });
    await app.start();
    app.recover();
    await tick();
    enter("SAVE");
    await tick();
    expect(host.files.written).toHaveLength(0);
    expect(host.files.saved.map((save) => save.name)).toEqual(["A.dxf"]);
  });

  test("a write the browser refuses falls back to asking where", async () => {
    const { host, tick, enter } = harness();
    host.files.writesBack = true;
    enter("L", "0,0", "10,0", "", "SAVE");
    await tick();
    host.files.writeAnswer = false;
    enter("C", "5,5", "1", "SAVE");
    await tick();
    expect(host.files.written).toHaveLength(0);
    expect(host.files.saved).toHaveLength(2);
  });

  test("without write-back, SAVE and SAVEAS both download under the drawing's name", async () => {
    const { app, host, tick, enter } = harness();
    host.files.fileToPick = { name: "plan.dxf", bytes: encode(cleanFile) };
    enter("OPEN");
    await tick();
    enter("L", "0,0", "10,0", "", "SAVE");
    await tick();
    enter("SAVEAS", "");
    await tick();
    expect(host.files.saved.map((save) => save.name)).toEqual(["plan.dxf", "plan.dxf"]);
    expect(host.files.written).toHaveLength(0);
    expect(app.ui.getSnapshot().unsavedChanges).toBe(false);
  });
});

describe("menu macros (ADR-0034)", () => {
  test("a pause waits for the user's answer, then the rest is typed", () => {
    const { app, enter } = harness();
    app.runMacro({ command: "ARC", steps: [PAUSE, "C"] });
    expect(app.ui.getSnapshot().prompt).toBe("Specify start point of arc:");
    enter("0,0");
    expect(app.ui.getSnapshot().prompt).toBe("Specify center point of arc:");
  });

  test("a paused macro is dropped when its command ends", () => {
    const { app, enter } = harness();
    app.runMacro({ command: "ARC", steps: [PAUSE, "C"] });
    app.key(KeyAction.Escape);
    enter("ARC", "0,0");
    expect(app.ui.getSnapshot().prompt).toBe("Specify second point of arc or [Center]:");
  });

  test("a selection pause waits until the objects are chosen, or not at all when they are", () => {
    const { app, enter } = harness();
    enter("L", "0,0", "10,0", "", "L", "0,5", "10,5", "");
    app.runMacro({ command: "DRAWORDER", steps: [SELECTION, "B"] });
    expect(app.ui.getSnapshot().prompt).toMatch(/^Select objects/);
    enter("L", "");
    expect(app.ui.getSnapshot().log.at(-1)).toBe("1 object sent to the back.");

    // Chosen beforehand: the command does not ask, and the macro goes straight on.
    enter("LAST");
    app.runMacro({ command: "DRAWORDER", steps: [SELECTION, "F"] });
    expect(app.ui.getSnapshot().log.at(-1)).toBe("1 object brought to the front.");
  });
});

describe("open", () => {
  // #586: a plain file input, as in Firefox and Safari, whose read was let fail unsaid.
  test("a file an input gives that cannot be read is said in the log, and the next one opens", async () => {
    const input = Object.assign(new EventTarget(), {
      files: [] as { name: string; arrayBuffer: () => Promise<ArrayBuffer> }[],
      click: () => undefined,
    });
    vi.stubGlobal("document", { createElement: () => input });
    const traced = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const gone = new DOMException("The requested file could not be read.", "NotReadableError");
    try {
      const { app, tick, enter, segmentCount } = harness(downloadFiles);
      enter("L", "0,0", "10,0", "", "OPEN");
      input.files = [{ name: "plan.dxf", arrayBuffer: () => Promise.reject(gone) }];
      input.dispatchEvent(new Event("change"));
      await tick();
      expect(app.ui.getSnapshot().log.at(-1)).toBe(
        "The file could not be opened: The requested file could not be read.",
      );
      expect(traced).toHaveBeenCalledWith(gone);
      expect(segmentCount(), "the drawing stays").toBe(1);

      enter("OPEN");
      const bytes = encode(cleanFile);
      input.files = [
        { name: "plan.dxf", arrayBuffer: () => Promise.resolve(bytes.slice().buffer) },
      ];
      input.dispatchEvent(new Event("change"));
      await tick();
      expect(app.ui.getSnapshot().documentName).toBe("plan.dxf");
    } finally {
      traced.mockRestore();
      vi.unstubAllGlobals();
    }
  });

  test("a file read slowly asks before it replaces what was drawn meanwhile", async () => {
    // What the user does while the file is read, and whether that is asked about.
    for (const [meanwhile, asks] of [
      [["L", "0,0", "10,0", ""], true],
      [["NEW", "L", "0,0", "10,0", ""], true],
      [[], false],
    ] as const) {
      const { app, host, tick, enter } = harness();
      let read = () => {};
      host.files.reading = new Promise((resolve) => (read = resolve));
      host.files.fileToPick = { name: "plan.dxf", bytes: encode(cleanFile) };
      enter("OPEN");
      await tick();
      enter(...meanwhile);
      await tick();
      expect(host.confirmations).toEqual([]);
      host.confirmAnswer = false;
      read();
      await tick();
      await tick();
      expect(host.confirmations).toEqual(asks ? [DISCARD_CHANGES_MESSAGE] : []);
      expect(app.ui.getSnapshot()).toMatchObject(
        asks
          ? { documentName: undefined, unsavedChanges: true }
          : { documentName: "plan.dxf", unsavedChanges: false },
      );
      if (!asks) continue;

      // Asked again, and agreed to: the file takes the drawing's place.
      host.confirmAnswer = true;
      enter("OPEN");
      await tick();
      await tick();
      expect(app.ui.getSnapshot().documentName).toBe("plan.dxf");
      // Agreed to once, and nothing drawn since: not asked twice.
      expect(host.confirmations).toHaveLength(2);
    }
  });

  test("OPEN replaces the drawing with the picked file", async () => {
    const { app, host, tick, enter, segmentCount } = harness();
    host.files.fileToPick = { name: "plan.dxf", bytes: encode(cleanFile) };

    enter("OPEN");
    await tick();

    expect(segmentCount()).toBe(1);
    expect(app.ui.getSnapshot()).toMatchObject({
      documentName: "plan.dxf",
      unsavedChanges: false,
      exportLosses: [],
    });
    expect(app.ui.getSnapshot().log.at(-1)).toBe("Imported 1 line.");
  });

  test("an export after opening keeps the file's name", async () => {
    const { host, tick, enter } = harness();
    host.files.fileToPick = { name: "plan.dxf", bytes: encode(cleanFile) };
    enter("OPEN");
    await tick();
    enter("SAVE");
    await tick();
    expect(host.files.saved[0]?.name).toBe("plan.dxf");
  });

  test("cancelling the picker changes nothing", async () => {
    const { app, host, tick, enter, segmentCount } = harness();
    enter("L", "0,0", "10,0", "");
    host.files.fileToPick = undefined;
    enter("OPEN");
    await tick();
    expect(segmentCount()).toBe(1);
    expect(app.ui.getSnapshot().documentName).toBeUndefined();
  });

  test("asks before discarding unexported changes", async () => {
    const { host, tick, enter, segmentCount } = harness();
    enter("L", "0,0", "10,0", "", "L", "0,5", "10,5", "");
    host.files.fileToPick = { name: "plan.dxf", bytes: encode(cleanFile) };

    host.confirmAnswer = false;
    enter("OPEN");
    await tick();
    expect(host.confirmations).toEqual([DISCARD_CHANGES_MESSAGE]);
    expect(host.files.picks).toBe(0);
    expect(segmentCount()).toBe(2);

    host.confirmAnswer = true;
    enter("OPEN");
    await tick();
    expect(segmentCount()).toBe(1);
  });

  test("NEW asks before discarding, then empties the drawing and forgets its file (#245)", async () => {
    const { app, host, tick, enter, segmentCount } = harness();
    host.files.writesBack = true;
    host.files.fileToPick = { name: "plan.dxf", bytes: encode(cleanFile) };
    enter("OPEN");
    await tick();
    enter("L", "0,5", "10,5", "");

    host.confirmAnswer = false;
    enter("NEW");
    await tick();
    expect(host.confirmations).toEqual([DISCARD_CHANGES_MESSAGE]);
    expect(segmentCount()).toBe(2);

    host.confirmAnswer = true;
    enter("NEW");
    await tick();
    expect(segmentCount()).toBe(0);
    expect(app.ui.getSnapshot()).toMatchObject({
      documentName: undefined,
      unsavedChanges: false,
      canUndo: false,
    });
    expect(host.autosave.record).toBeUndefined();

    // No file to write back to: saving asks where.
    enter("L", "0,0", "5,0", "", "SAVE");
    await tick();
    expect(host.files.written).toHaveLength(0);
    expect(host.files.saved.map((save) => save.name)).toEqual(["drawing.dxf"]);
  });

  // #318: the format is read from the bytes, not the name.
  test("a DWG opens by its bytes, whatever its extension, and SAVE writes it back as DWG", async () => {
    const dwg = new Uint8Array(
      await readFile(
        new URL("../../../test-data/dwg/valid/ezdxf-r12-three-lines.AC1015.dwg", import.meta.url),
      ),
    );
    const { app, host, tick, enter, segmentCount } = harness();
    host.files.writesBack = true;
    host.files.fileToPick = { name: "plan.dwg", bytes: dwg, target: { name: "plan.dwg" } };
    enter("OPEN");
    await tick();
    expect(segmentCount()).toBe(3);
    expect(app.ui.getSnapshot()).toMatchObject({
      documentName: "plan.dwg",
      documentFormat: "dwg2000",
    });
    expect(app.ui.getSnapshot().log).toContain("Imported 3 lines.");

    // SAVE keeps the format the file came in (#319): the DWG is written back.
    enter("L", "0,0", "5,5", "", "SAVE");
    await tick();
    expect(host.files.saved).toHaveLength(0);
    expect(host.files.written.map((write) => write.name)).toEqual(["plan.dwg"]);
    expect(signature(host.files.written[0]?.bytes)).toBe("AC1015");
    expect(app.ui.getSnapshot().log.at(-1)).toBe("Drawing exported as DWG 2000.");

    // The same bytes under a misleading name are still the DWG.
    host.files.fileToPick = { name: "plan.dxf", bytes: dwg };
    enter("OPEN");
    await tick();
    expect(segmentCount()).toBe(3);
    expect(app.ui.getSnapshot()).toMatchObject({
      documentName: "plan.dxf",
      documentFormat: "dwg2000",
    });
  });

  // #319: SAVEAS takes the format; the picker is offered every drawing
  // type, the chosen one first; the file is named by the format.
  test("SAVEAS writes the format chosen, under the format's extension, and SAVE keeps it", async () => {
    const { app, host, tick, enter } = harness();
    host.files.writesBack = true;
    enter("L", "0,0", "10,0", "");
    enter("SAVEAS", "DWG2004");
    await tick();
    expect(host.files.saved).toHaveLength(1);
    expect(host.files.saved[0]).toMatchObject({
      name: "drawing.dwg",
      mimeType: "application/acad",
      format: "dwg2004",
    });
    expect(signature(host.files.saved[0]?.bytes)).toBe("AC1018");
    expect(app.ui.getSnapshot()).toMatchObject({
      documentName: "drawing.dwg",
      documentFormat: "dwg2004",
      unsavedChanges: false,
    });
    expect(saveTypesFor("application/acad", "dwg2004").map((type) => type.description)).toEqual([
      "DWG drawing (AutoCAD 2004)",
    ]);

    // SAVE writes the same format back to the same file.
    enter("L", "0,1", "10,1", "", "SAVE");
    await tick();
    expect(host.files.written.map((write) => write.name)).toEqual(["drawing.dwg"]);
    expect(signature(host.files.written[0]?.bytes)).toBe("AC1018");

    // SAVEAS to another format asks where, names the file by it, and the
    // drawing is of that format from then on; DXFOUT is DXF with no question.
    enter("SAVEAS", "DWG2007");
    await tick();
    expect(host.files.saved.map((save) => save.name)).toEqual(["drawing.dwg", "drawing.dwg"]);
    expect(signature(host.files.saved[1]?.bytes)).toBe("AC1021");
    expect(app.ui.getSnapshot().documentFormat).toBe("dwg2007");
    enter("DXFOUT");
    await tick();
    expect(host.files.saved[2]).toMatchObject({ name: "drawing.dxf", format: "dxf" });
    expect(host.files.saved[2]?.text).toContain("AcDbLine");
    expect(app.ui.getSnapshot().documentFormat).toBe("dxf");
    expect(host.files.written).toHaveLength(1);
  });

  test("a file that cannot be read keeps the drawing and explains why", async () => {
    const { app, host, tick, enter, segmentCount } = harness();
    enter("L", "0,0", "10,0", "");
    enter("DXFOUT"); // so opening does not ask about unsaved changes
    host.files.fileToPick = { name: "broken.dxf", bytes: encode("not a dxf file\n") };

    enter("OPEN");
    await tick();

    expect(segmentCount()).toBe(1);
    expect(app.ui.getSnapshot().log.at(-1)).toBe(
      "Cannot open broken.dxf: line 1: expected a DXF group code.",
    );
    // The drawing is still the one saved as drawing.dxf, not the broken file.
    expect(app.ui.getSnapshot().documentName).toBe("drawing.dxf");
  });
});

// #584: nothing asks for the file again, so a command left waiting for one
// would take no answer but Escape.
describe("a file a command waits for", () => {
  const commands: [string, string[], string][] = [
    ["INSERT", ["INSERT", "~"], "The file could not be inserted"],
    ["FLOORPLAN", ["FLOORPLAN", "F"], "The brief could not be read"],
    ["IMAGEATTACH", ["IAT"], "The picture could not be attached"],
  ];

  test.each(commands)("%s ends when it cannot be read, and says why", async (_, typed, what) => {
    const { app, host, tick, enter } = harness();
    const trace = vi.spyOn(console, "error").mockImplementation(() => undefined);
    host.files.unreadable = new DOMException("The file could not be found.", "NotFoundError");
    enter(...typed);
    await tick();
    expect(host.files.picks).toBe(1);
    expect(app.ui.getSnapshot().prompt).toBe("Command:");
    expect(app.ui.getSnapshot().log.at(-1)).toBe(`${what}: The file could not be found.`);
    expect(trace).toHaveBeenCalledTimes(1);
    trace.mockRestore();
    // The next command is taken as usual.
    enter("L", "0,0", "1,1", "");
    expect(app.ui.getSnapshot().canUndo).toBe(true);
  });

  test.each(commands)("%s ends when none is picked", async (_, typed) => {
    const { app, tick, enter } = harness();
    enter(...typed);
    await tick();
    expect(app.ui.getSnapshot().prompt).toBe("Command:");
    expect(app.ui.getSnapshot().log.at(-1)).toBe("*Cancel*");
  });

  test("INSERT ends when the file is no drawing, and says why", async () => {
    const { app, host, tick, enter } = harness();
    host.files.fileToPick = { name: "bad.dxf", bytes: encode("not a drawing") };
    enter("INSERT", "~");
    await tick();
    expect(app.ui.getSnapshot().prompt).toBe("Command:");
    expect(app.ui.getSnapshot().log).toContain(
      "Cannot insert bad.dxf: line 1: expected a DXF group code.",
    );
    expect(app.ui.getSnapshot().canUndo).toBe(false);
  });
});

// DESIGN §24.2: warn before a potentially lossy export.
describe("unsupported content", () => {
  test("is reported on import and confirmed before export", async () => {
    const { app, host, tick, enter } = harness();
    host.files.fileToPick = { name: "mixed.dxf", bytes: encode(mixedFile) };
    enter("OPEN");
    await tick();

    const losses = ["Not imported (unsupported): 1 TRACE."];
    expect(app.ui.getSnapshot().exportLosses).toEqual(losses);
    expect(app.ui.getSnapshot().importReport).toEqual({
      serial: 1,
      lines: ["Imported 1 line.", ...losses],
    });
    expect(app.ui.getSnapshot().log.slice(-2)).toEqual(["Imported 1 line.", ...losses]);

    // The warning names the losses; cancelling exports nothing.
    enter("DXFOUT");
    await tick();
    expect(app.ui.getSnapshot().exportWarning).toEqual(losses);
    expect(host.files.saved).toHaveLength(0);
    app.cancelExport();
    expect(app.ui.getSnapshot().exportWarning).toBeUndefined();
    expect(host.files.saved).toHaveLength(0);
    expect(host.confirmations).toEqual([]);

    // Asked again and told to go ahead: the file, without what was lost.
    enter("DXFOUT");
    await tick();
    app.exportAnyway();
    await tick();
    expect(app.ui.getSnapshot().exportWarning).toBeUndefined();
    expect(host.files.saved).toHaveLength(1);
    expect(host.files.saved[0]?.text).not.toContain("HATCH");
    // Exporting does not bring the lost content back.
    expect(app.ui.getSnapshot().exportLosses).toEqual(losses);

    // The report is dismissed from the screen; the log keeps its lines.
    app.dismissImportReport();
    await tick();
    expect(app.ui.getSnapshot().importReport).toBeUndefined();
    expect(app.ui.getSnapshot().log).toEqual(
      expect.arrayContaining(["Imported 1 line.", ...losses]),
    );
  });
});

// #140: the Layers panel acts through the command line and reads the UI state.
describe("layers for the panel", () => {
  test("the UI state lists the layers, and a panel action is LAYER with its answers", async () => {
    const { app, tick, enter } = harness();
    await tick();
    expect(app.ui.getSnapshot().layers).toEqual([
      {
        name: "0",
        color: 7,
        on: true,
        frozen: false,
        locked: false,
        plotted: true,
        current: true,
        linetype: "Continuous",
        lineweight: "Default",
      },
    ]);

    app.run("LAYER", "New", "walls", "");
    app.run("LAYER", "Set", "walls", "");
    app.run("LAYER", "Lock", "walls", "");
    await tick();
    const snapshot = app.ui.getSnapshot();
    expect(snapshot.layers.map((layer) => [layer.name, layer.current, layer.locked])).toEqual([
      ["0", false, false],
      ["walls", true, true],
    ]);
    // Every step is in the log, as if typed.
    expect(snapshot.log).toContain(
      "Press Enter to finish or [?/New/Set/Color/LWeight/LType/ON/OFF/Freeze/Thaw/Lock/Unlock/Plot/NOPlot/Rename/Delete]: New",
    );
    expect(snapshot.log).toContain("Enter name(s) for new layer(s): walls");
    expect(snapshot.log).toContain("1 layer created.");
    expect(snapshot.log).toContain('Current layer: "walls"');
    expect(snapshot.log).toContain("1 layer locked.");
    expect(snapshot.command).toBeUndefined();

    // A refusal is explained in the log; nothing else happens.
    app.run("LAYER", "Delete", "walls", "");
    await tick();
    expect(app.ui.getSnapshot().log.at(-2)).toBe(
      'Layer "walls" is the current layer: it cannot be switched off, frozen, or deleted.',
    );
    expect(app.ui.getSnapshot().layers).toHaveLength(2);

    // Undo takes the whole panel action back at once.
    enter("U");
    await tick();
    expect(app.ui.getSnapshot().layers[1]?.locked).toBe(false);
  });

  test("a refused answer ends a panel's script and the command, so no answer lands on the wrong question", async () => {
    const { app, tick } = harness();
    // A layer has no ByLayer lineweight: LAYER says so and asks again. The
    // layer's name, typed next, must not become the lineweight.
    app.run("LAYER", "LWeight", "ByLayer", "0", "");
    await tick();
    let snapshot = app.ui.getSnapshot();
    expect(snapshot.command).toBeUndefined();
    expect(snapshot.log).toContain(
      "A layer needs a lineweight of its own, not ByLayer or ByBlock.",
    );
    expect(snapshot.log).not.toContain("Enter lineweight (mm or Default): 0");
    expect(snapshot.layers[0]?.lineweight).toBe("Default");

    // The command line is free again, and the next action goes through.
    app.run("LAYER", "LWeight", "0.35", "0", "");
    app.run("LAYER", "Color", "nonsense", "0", "");
    app.run("LAYER", "Color", "red", "0", "");
    await tick();
    snapshot = app.ui.getSnapshot();
    expect(snapshot.command).toBeUndefined();
    expect(snapshot.layers[0]).toMatchObject({ lineweight: "0.35 mm", color: 1 });
  });
});

// #141: the Properties panel reads a bounded summary and changes through CHPROP.
describe("properties for the panel", () => {
  test("the UI state summarises the selection; a panel change is CHPROP with its answers", async () => {
    const { app, engine, tick, enter } = harness();
    enter("L", "0,0", "30,40", "", "LA", "N", "walls", "");
    await tick();
    expect(app.ui.getSnapshot().selection).toMatchObject({ count: 0, headline: "No selection" });
    expect(app.ui.getSnapshot().linetypes).toEqual(["Continuous"]);

    // A click on the line at the idle prompt selects it. The view is 800×600
    // with the origin at its centre and y up.
    app.loop.invalidate(engine.pointerDown(415, 280, 0, 0));
    app.loop.invalidate(engine.pointerUp(415, 280, 0, 0));
    await tick();
    const { selection } = app.ui.getSnapshot();
    expect(selection).toMatchObject({
      count: 1,
      headline: "1 line",
      kinds: [["line", 1]],
      layer: "0",
      color: "ByLayer",
      linetype: "ByLayer",
      lineweight: "ByLayer",
    });
    expect(selection.geometry).toEqual([
      ["Start", "0.0000, 0.0000"],
      ["End", "30.0000, 40.0000"],
      ["Length", "50.0000"],
      ["Angle", "53.1301°"],
    ]);

    app.run("CHPROP", "LAyer", "walls", "");
    app.run("CHPROP", "Color", "red", "");
    await tick();
    const changed = app.ui.getSnapshot();
    expect(changed.selection).toMatchObject({ layer: "walls", color: "red" });
    expect(changed.log).toContain('1 object changed to layer "walls".');
    expect(changed.log).toContain("1 object changed to red.");
    expect(changed.command).toBeUndefined();

    app.key(KeyAction.Escape);
    await tick();
    expect(app.ui.getSnapshot().selection.count).toBe(0);
  });
});

// #176: a panic in the engine leaves the drawing recoverable.
describe("a panic in the engine", () => {
  test("is told, keeps the autosave as it was, declines everything, and reloads on request", async () => {
    const { app, engine, host, tick, elapse, timers, scheduled, enter } = harness();
    await tick();
    enter("L", "0,0", "100,50", "");
    await tick();
    await elapse();
    expect(host.autosave.saves).toBe(1);
    const kept = host.autosave.record;
    // A change the pause has not kept yet, then the panic.
    enter("C", "10,10", "5");
    await tick();
    expect(timers).toHaveLength(1);
    expect(() => engine.panicForTest()).toThrow(EngineFailure);

    expect(app.failed).toBe(true);
    const failure = app.ui.getSnapshot().failure;
    expect(failure?.message).toContain("asked to fail");
    expect(failure?.keptAt).toBe(kept?.savedAt);
    expect(timers, "the pending autosave is cancelled").toHaveLength(0);

    // Nothing reaches the engine: no throw, no frame, no write.
    scheduled.length = 0;
    expect(() => enter("L", "0,0", "1,1", "")).not.toThrow();
    app.key(KeyAction.Escape);
    app.loop.invalidate(Dirty.Scene);
    app.loop.queuePointerMove({ x: 1, y: 1, modifiers: 0 });
    expect(app.historyPrevious()).toBeUndefined();
    expect(scheduled).toHaveLength(0);
    await elapse();
    expect(host.autosave.saves).toBe(1);
    expect(host.autosave.record).toBe(kept);

    app.reload();
    expect(host.reloads).toBe(1);
    expect(() => app.dispose()).not.toThrow();
  });
});

// #178, ADR-0024: the snapshot is written in slices, a turn of the event
// loop apart, and abandoned when the drawing changes under it.
describe("the autosave in slices", () => {
  test("a change while the snapshot is being written abandons it; the next pause keeps both", async () => {
    const { app, host, tick, timers, enter, decode } = harness();
    await tick();
    // Many entities: more than one slice.
    enter("L");
    for (let i = 0; i <= SNAPSHOT_SLICE + 1; i += 1) enter(`${i},0`);
    enter("");
    await tick();
    expect(timers).toHaveLength(1);
    // The pause ends: the first slice runs and schedules the next.
    timers.splice(0).forEach((timer) => timer.callback());
    expect(timers.map((timer) => timer.ms)).toEqual([0]);
    expect(host.autosave.saves).toBe(0);

    // A change now: the slice under way finds the drawing changed.
    enter("C", "10,10", "5");
    await tick();
    const slice = timers.findIndex((timer) => timer.ms === 0);
    timers.splice(slice, 1).forEach((timer) => timer.callback());
    await tick();
    expect(host.autosave.saves, "abandoned, not written").toBe(0);
    // The change scheduled its own pause; when it ends, the whole drawing is kept.
    expect(timers.map((timer) => timer.ms)).toEqual([AUTOSAVE_DELAY_MS]);
    for (let round = 0; round < 100 && timers.length > 0; round += 1) {
      timers.splice(0).forEach((timer) => timer.callback());
      await tick();
    }
    expect(host.autosave.saves).toBe(1);
    const kept = decode(host.autosave.record) ?? "";
    expect(kept).toContain("CIRCLE");
    expect(kept.split("\nAcDbLine\n").length - 1).toBe(SNAPSHOT_SLICE + 1);
    expect(app.ui.getSnapshot().unsavedChanges).toBe(true);
  });

  test("a SAVEAS while the autosave is in slices never pairs one file's name with the other (#575)", async () => {
    // Only a real handle is kept: these are, to the app.
    class Handle {
      constructor(readonly name: string) {}
    }
    vi.stubGlobal("FileSystemFileHandle", Handle);
    const target = (name: string): FileTarget => ({
      name,
      handle: new Handle(name) as unknown as FileSystemFileHandle,
    });
    const { app, host, tick, timers, enter } = harness();
    host.files.writesBack = true;
    host.files.fileToPick = { name: "A.dxf", bytes: encode(cleanFile), target: target("A.dxf") };
    enter("OPEN");
    await tick();
    enter("L");
    for (let i = 0; i <= SNAPSHOT_SLICE + 1; i += 1) enter(`${i},0`);
    enter("");
    await tick();
    const kept = vi.spyOn(host.autosave, "save");
    // The pause ends: the autosave's first slice runs and schedules the next.
    timers.splice(0).forEach((timer) => timer.callback());
    expect(timers.map((timer) => timer.ms)).toContain(0);

    // Saved to B before the slices are done.
    vi.spyOn(host.files, "saveAs").mockResolvedValue(target("B.dxf"));
    enter("SAVEAS", "");
    await tick();
    expect(app.ui.getSnapshot().documentName).toBe("B.dxf");
    for (let round = 0; round < 100 && timers.length > 0; round += 1) {
      timers.splice(0).forEach((timer) => timer.callback());
      await tick();
    }
    await tick();
    const pairs = kept.mock.calls.map(([record]) => [record.name, record.handle?.name]);
    expect(pairs).toEqual([
      ["A.dxf", "A.dxf"],
      ["B.dxf", "B.dxf"],
    ]);
    vi.unstubAllGlobals();
  });

  test("a save while the autosave is in slices leaves the drawing kept as exported (#407)", async () => {
    const { app, host, tick, timers, enter, decode } = harness();
    await tick();
    enter("L");
    for (let i = 0; i <= SNAPSHOT_SLICE + 1; i += 1) enter(`${i},0`);
    enter("");
    await tick();
    // The pause ends: the autosave's first slice runs and schedules the next.
    timers.splice(0).forEach((timer) => timer.callback());
    expect(timers.map((timer) => timer.ms)).toEqual([0]);

    // Saved now, before the autosave's slices are done.
    enter("DXFOUT");
    await tick();
    for (let round = 0; round < 100 && timers.length > 0; round += 1) {
      timers.splice(0).forEach((timer) => timer.callback());
      await tick();
    }
    await tick();
    expect(host.files.saved).toHaveLength(1);
    expect(app.ui.getSnapshot().unsavedChanges).toBe(false);
    expect(host.autosave.record?.exported, "a file holds the drawing").toBe(true);
    expect((decode(host.autosave.record) ?? "").split("\nAcDbLine\n").length - 1).toBe(
      SNAPSHOT_SLICE + 1,
    );
  });

  test("an edit after the save, before the waiting keep runs, is kept as not exported (#407)", async () => {
    const { app, host, tick, timers, enter, decode } = harness();
    await tick();
    enter("L");
    for (let i = 0; i <= SNAPSHOT_SLICE + 1; i += 1) enter(`${i},0`);
    enter("");
    await tick();
    timers.splice(0).forEach((timer) => timer.callback());
    expect(timers.map((timer) => timer.ms)).toEqual([0]);

    // Saved during the autosave's slices; then, before its keep runs, a
    // circle the file does not hold.
    enter("DXFOUT");
    await tick();
    enter("C", "10,10", "5");
    for (let round = 0; round < 100 && timers.length > 0; round += 1) {
      timers.splice(0).forEach((timer) => timer.callback());
      await tick();
    }
    await tick();
    expect(host.files.saved).toHaveLength(1);
    expect(host.files.saved[0]?.text).not.toContain("CIRCLE");
    expect(app.ui.getSnapshot().unsavedChanges).toBe(true);
    expect(host.autosave.record?.exported, "no file holds the circle").toBe(false);
    expect(decode(host.autosave.record)).toContain("CIRCLE");
  });
});

// #186: what the browser kept is given back on start, and kept again when it changes.
describe("settings", () => {
  test("the toggles, the unit, and the aliases come back as last left, and the theme is applied", async () => {
    const { app, host, tick } = harness();
    host.settings.kept = {
      toggles: ToggleBit.Ortho | ToggleBit.Lineweight,
      unit: "in",
      aliases: "LL, LAYER\n",
      autosaveDelayMs: 2500,
      theme: "light",
    };
    await app.start();
    await tick();
    const ui = app.ui.getSnapshot();
    expect(ui.toggles).toBe(ToggleBit.Ortho | ToggleBit.Lineweight);
    expect(ui.unit).toBe("in");
    expect(ui.userAliases).toBe("LL, LAYER\n");
    expect(host.themes).toEqual(["light"]);
    expect(app.settings.getSnapshot()).toMatchObject({ theme: "light", autosaveDelayMs: 2500 });
    // Nothing changed: nothing was written back.
    expect(host.settings.saves).toBe(0);

    // The alias is a command; the delay is the kept one.
    app.submitText("LL");
    await tick();
    expect(app.ui.getSnapshot().command).toBe("LAYER");
    app.key(KeyAction.Escape);
    app.submitText("L");
    app.submitText("0,0");
    app.submitText("10,0");
    app.submitText("");
    await tick();
    expect(host.autosave.saves).toBe(0);
  });

  test("a toggle flipped, an alias defined, and a unit set are kept, once each", async () => {
    const { app, host, tick } = harness();
    await app.start();
    await tick();
    app.key(KeyAction.ToggleGrid);
    await tick();
    expect(host.settings.saves).toBe(1);
    expect(host.settings.kept.toggles).toBe(ToggleBit.Osnap);
    expect(host.settings.kept.theme).toBe("dark");

    app.submitText("ALIASEDIT");
    app.submitText("CC, CIRCLE");
    await tick();
    expect(host.settings.kept.aliases).toBe("CC, CIRCLE\n");
    // Not millimetres, which a first drawing is in already (#358).
    app.submitText("UNITS");
    app.submitText("CM");
    await tick();
    expect(host.settings.kept.unit).toBe("cm");
    expect(host.settings.saves).toBe(3);

    // Pointer movement and drawing change no setting: nothing more is written.
    app.submitText("L");
    app.submitText("0,0");
    app.submitText("10,0");
    app.submitText("");
    await tick();
    expect(host.settings.saves).toBe(3);
  });

  test("SETTINGS opens the panel; the theme and the delay set there are applied and kept", async () => {
    const { app, host, tick, timers, enter } = harness();
    await app.start();
    expect(app.settings.getSnapshot().open).toBe(false);
    app.submitText("SETTINGS");
    await tick();
    expect(app.settings.getSnapshot().open).toBe(true);
    app.closeSettings();
    expect(app.settings.getSnapshot().open).toBe(false);

    // Whoever hears of the change — the canvas, re-reading its palette —
    // finds the page already in the new theme.
    const heard: string[] = [];
    app.settings.subscribe(() => heard.push(host.themes.at(-1) ?? ""));
    app.setTheme("light");
    expect(heard).toEqual(["light"]);
    expect(host.themes).toEqual(["dark", "light"]);
    expect(host.settings.kept.theme).toBe("light");
    app.setAutosaveDelay(3000);
    expect(host.settings.kept.autosaveDelayMs).toBe(3000);
    app.setAutosaveDelay(5);
    expect(app.settings.getSnapshot().autosaveDelayMs).toBe(100);

    enter("L", "0,0", "100,50", "");
    await tick();
    expect(timers[0]?.ms).toBe(100);
  });

  test("settings a browser cannot read are nothing kept", () => {
    expect(parseSettings(null)).toEqual({});
    expect(parseSettings("not json")).toEqual({});
    expect(parseSettings("[1]")).toEqual({});
    expect(parseSettings('{"toggles":"x","unit":3,"theme":"blue","autosaveDelayMs":-1}')).toEqual(
      {},
    );
    expect(
      parseSettings(
        '{"toggles":5,"unit":"mm","aliases":"A, LINE","theme":"light","autosaveDelayMs":0}',
      ),
    ).toEqual({
      toggles: 5,
      unit: "mm",
      aliases: "A, LINE",
      theme: "light",
      autosaveDelayMs: 0,
    });
  });
});

// #187: PLOT makes a PDF of model space and offers it under the drawing's name.
describe("pictures (ADR-0042 §3, #525)", () => {
  const PNG_START = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

  test("a photograph is made a JPEG at most 2,048 pixels on its long side, and placed", async () => {
    const { app, host, tick, enter } = harness();
    host.files.fileToPick = { name: "site photo.heic", bytes: new Uint8Array([0, 0, 0, 24]) };
    enter("IAT");
    await tick();
    expect(host.pictures.asked).toEqual(["JPEG 2048 × 1536"]);
    const log = () => app.ui.getSnapshot().log;
    expect(log().at(-1)).toBe('"site photo": 2048 × 1536 pixels, JPEG.');
    expect(app.ui.getSnapshot().prompt).toBe("Specify insertion point:");
    enter("0,0", "", "");
    expect(log().at(-1)).toBe('Attached "site photo", 2048 × 1536 pixels, 2048.0000 across.');
  });

  test("a lossless picture is made an opaque PNG, grey where it is grey, and a small one is not enlarged", async () => {
    const { app, host, enter } = harness();
    host.pictures.size = [300, 200];
    host.pictures.grey = true;
    host.files.fileToPick = { name: "scan.png", bytes: PNG_START };
    enter("IAT");
    // The PNG is compressed by the browser's deflate: a few turns of the loop.
    await vi.waitFor(() =>
      expect(app.ui.getSnapshot().log.at(-1)).toBe('"scan": 300 × 200 pixels, PNG.'),
    );
    expect(host.pictures.asked).toEqual(["pixels 300 × 200"]);
    app.key(KeyAction.Escape);
    // Tall, and in colour: the long side is the height.
    host.pictures.size = [1000, 5000];
    host.pictures.grey = false;
    enter("IAT");
    await vi.waitFor(() =>
      expect(app.ui.getSnapshot().log.at(-1)).toBe('"scan": 410 × 2048 pixels, PNG.'),
    );
    expect(host.pictures.asked.at(-1)).toBe("pixels 410 × 2048");
  });

  test("the longest side is a setting, kept, and held within what the engine takes", async () => {
    const { app, host, tick, enter } = harness();
    await app.start();
    app.setPictureSide(1024);
    expect(host.settings.kept.pictureSide).toBe(1024);
    host.files.fileToPick = { name: "photo.jpg", bytes: jpegHeader(10, 10) };
    enter("IAT");
    await tick();
    expect(host.pictures.asked).toEqual(["JPEG 1024 × 768"]);
    app.key(KeyAction.Escape);
    app.setPictureSide(100_000);
    expect(host.settings.kept.pictureSide).toBe(8192);
    enter("IAT");
    await tick();
    expect(host.pictures.asked.at(-1)).toBe("JPEG 4000 × 3000");
    expect(parseSettings('{"pictureSide":1536}')).toEqual({ pictureSide: 1536 });
  });

  test("no picture chosen gives up, and one the browser cannot read says why", async () => {
    const { app, host, tick, enter } = harness();
    enter("IAT");
    await tick();
    expect(app.ui.getSnapshot().prompt).toBe("Command:");
    host.files.fileToPick = { name: "odd.xyz", bytes: new Uint8Array([1, 2, 3]) };
    host.pictures.refusal = new Error("the browser cannot read it as a picture");
    enter("IAT");
    await tick();
    expect(app.ui.getSnapshot().prompt).toBe("Command:");
    expect(app.ui.getSnapshot().log.at(-1)).toBe(
      "The picture could not be attached: the browser cannot read it as a picture.",
    );
  });
});

describe("PDF pages (ADR-0042 §3, #528)", () => {
  const PDF = new TextEncoder().encode("%PDF-1.4\n%fake\n");

  // #529: a request's picture is made as a command's is, within what the
  // service takes too, and touches neither the command line nor the drawing.
  test("a picture for a request to the AI is picked beside the drawing", async () => {
    const { app, host, enter } = harness();
    await app.start();
    app.setPictureSide(4000);
    const before = app.ui.getSnapshot().prompt;
    host.files.fileToPick = { name: "photo.jpg", bytes: new Uint8Array([0xff, 0xd8, 0xff]) };
    expect(await app.pickPicture(2048)).toMatchObject({
      name: "photo.jpg",
      mediaType: "image/jpeg",
      width: 2048,
      height: 1536,
    });
    app.setPictureSide(512);
    host.pdf.pages = 1;
    host.files.fileToPick = { name: "site.pdf", bytes: PDF };
    expect(await app.pickPicture(2048)).toMatchObject({ mediaType: "image/png", width: 512 });
    host.files.fileToPick = undefined;
    expect(await app.pickPicture(2048)).toBeUndefined();
    expect(app.ui.getSnapshot().prompt).toBe(before);

    // A command waiting for its page gives up when a request asks for one.
    host.pdf.pages = 2;
    host.files.fileToPick = { name: "plans.pdf", bytes: PDF };
    enter("IAT");
    await vi.waitFor(() => expect(app.ui.getSnapshot().pdfPages).toBeDefined());
    host.files.fileToPick = { name: "other.pdf", bytes: PDF };
    const picking = app.pickPicture(2048);
    await vi.waitFor(() => expect(app.ui.getSnapshot().pdfPages?.name).toBe("other.pdf"));
    await vi.waitFor(() => expect(app.ui.getSnapshot().prompt).toBe("Command:"));
    app.choosePdfPage();
    expect(await picking).toMatchObject({ name: "other page 1.pdf" });
  });

  test("the page picked of a PDF is drawn 2,048 pixels on its long side and attached as a PNG", async () => {
    const { app, host, tick, enter } = harness();
    host.files.fileToPick = { name: "plans.pdf", bytes: PDF };
    enter("IAT");
    await vi.waitFor(() => expect(app.ui.getSnapshot().pdfPages).toBeDefined());
    expect(app.ui.getSnapshot().pdfPages).toMatchObject({ name: "plans.pdf", pages: 2, page: 1 });
    // Pages beyond the document are not offered.
    app.showPdfPage(5);
    expect(app.ui.getSnapshot().pdfPages?.page).toBe(2);
    app.showPdfPage(0);
    expect(app.ui.getSnapshot().pdfPages?.page).toBe(1);
    app.showPdfPage(2);
    await tick();
    app.choosePdfPage();
    expect(app.ui.getSnapshot().pdfPages).toBeUndefined();
    // Three million pixels are filtered and compressed: a busy machine takes over a second.
    await vi.waitFor(
      () =>
        expect(app.ui.getSnapshot().log.at(-1)).toBe('"plans page 2": 2048 × 1448 pixels, PNG.'),
      { timeout: 4000 },
    );
    expect(host.pdf.asked.at(-1)).toBe("page 2 at 2048");
    expect(host.pdf.closed).toBe(1);
    expect(app.ui.getSnapshot().prompt).toBe("Specify insertion point:");
    enter("0,0", "", "");
    expect(app.ui.getSnapshot().log.at(-1)).toBe(
      'Attached "plans page 2", 2048 × 1448 pixels, 2048.0000 across.',
    );
  });

  test("a one-page PDF asks for no page, and the setting bounds it", async () => {
    const { app, host, enter } = harness();
    await app.start();
    app.setPictureSide(1024);
    host.pdf.pages = 1;
    host.files.fileToPick = { name: "site.pdf", bytes: PDF };
    enter("IAT");
    await vi.waitFor(() =>
      expect(app.ui.getSnapshot().log.at(-1)).toBe('"site": 1024 × 724 pixels, PNG.'),
    );
    expect(host.pdf.asked).toEqual(["page 1 at 1024"]);
  });

  test("a page not chosen gives up, and a PDF the browser cannot read says why", async () => {
    const { app, host, tick, enter } = harness();
    host.files.fileToPick = { name: "plans.pdf", bytes: PDF };
    enter("IAT");
    await vi.waitFor(() => expect(app.ui.getSnapshot().pdfPages).toBeDefined());
    app.cancelPdfPage();
    await tick();
    expect(app.ui.getSnapshot().prompt).toBe("Command:");
    expect(host.pdf.closed).toBe(1);
    host.pdf.refusal = new Error("the PDF is protected by a password");
    enter("IAT");
    await tick();
    expect(app.ui.getSnapshot().prompt).toBe("Command:");
    expect(app.ui.getSnapshot().log.at(-1)).toBe(
      "The picture could not be attached: the PDF is protected by a password.",
    );
  });
});

describe("plot", () => {
  test("PLOT saves a PDF named after the drawing", async () => {
    const { app, host, tick, enter } = harness();
    enter("L", "0,0", "100,50", "", "PLOT", "A3", "E", "1:2", "Y", "M");
    await tick();
    expect(host.files.saved).toHaveLength(1);
    const [saved] = host.files.saved;
    expect(saved?.name).toBe("drawing.pdf");
    expect(saved?.mimeType).toBe("application/pdf");
    expect(saved?.text.startsWith("%PDF-1.4\n")).toBe(true);
    expect(saved?.text).toContain("/MediaBox [0 0 1190.551 841.89]");
    expect(saved?.text.endsWith("%%EOF\n")).toBe(true);
    expect(app.ui.getSnapshot().log.at(-1)).toBe(
      "Plotting the extents of model space in black on A3, at 1:2.",
    );
    // Plotting is not saving: the drawing is still unexported.
    expect(app.ui.getSnapshot().unsavedChanges).toBe(true);
  });

  // #194: a layout plots under the drawing's name and its own.
  test("PLOT on a layout saves the sheet under the layout's name", async () => {
    const { host, tick, enter } = harness();
    enter("LAYOUT", "N", "Sheet one", "L", "10,10", "200,10", "", "PLOT", "", "", "", "", "", "");
    await tick();
    expect(host.files.saved).toHaveLength(1);
    const [saved] = host.files.saved;
    expect(saved?.name).toBe("drawing-Sheet one.pdf");
    // An A3 landscape sheet, the title line at one to one.
    expect(saved?.text).toContain("/MediaBox [0 0 1190.551 841.89]");
    expect(saved?.text).toContain("\n28.346 28.346 m\n566.929 28.346 l\n");
  });
});

// The flange page's "Edit it in CadSlate2D".
describe("a part a link asked for", () => {
  const PART = commands(DEFAULTS.mm);
  const arcs = (h: ReturnType<typeof harness>) => h.engine.readScene((f) => f.arcs.length / 5);
  const kept = (): AutosaveRecord => ({
    name: "plan.dxf",
    bytes: encode(cleanFile),
    savedAt: 1,
    exported: false,
  });

  test("is drawn once the app has started, in its unit", async () => {
    const h = harness();
    await h.app.start();
    h.app.openPart(PART);
    await h.tick();
    // Eight holes, the bore, and the outside.
    expect(arcs(h)).toBe(10);
    expect(h.app.ui.getSnapshot().unit).toBe("mm");
    expect(h.app.ui.getSnapshot().command).toBeUndefined();
  });

  test("waits while a kept drawing is offered, which is not written over", async () => {
    const h = harness();
    h.host.autosave.leftBehind = [kept()];
    await h.app.start();
    h.app.openPart(PART);
    await h.tick();
    await h.elapse();
    expect(arcs(h)).toBe(0);
    expect(h.host.autosave.saves).toBe(0);
    expect(h.host.autosave.leftBehind).toHaveLength(1);
    expect(h.app.ui.getSnapshot().recovery?.partWaits).toBe(true);

    h.app.discardRecovery();
    await h.tick();
    expect(arcs(h)).toBe(10);
  });

  test("is not drawn over the drawing the user recovered", async () => {
    const h = harness();
    h.host.autosave.leftBehind = [kept()];
    await h.app.start();
    h.app.openPart(PART);
    h.app.recover();
    await h.tick();
    expect(arcs(h)).toBe(0);
    expect(h.segmentCount()).toBe(1);
  });

  test("is not drawn into what the user drew or opened while it waited", async () => {
    const drew = (h: ReturnType<typeof harness>) => h.enter("L", "0,0", "100,50", "");
    const opened = (h: ReturnType<typeof harness>) => {
      h.host.files.fileToPick = { name: "other.dxf", bytes: encode(cleanFile) };
      h.enter("OPEN");
    };
    for (const act of [drew, opened]) {
      const h = harness();
      h.host.autosave.leftBehind = [kept()];
      await h.app.start();
      h.app.openPart(commands(DEFAULTS.in));
      act(h);
      await h.tick();
      expect(h.app.ui.getSnapshot().recovery?.partWaits).toBe(false);
      const unit = h.app.ui.getSnapshot().unit;
      h.app.discardRecovery();
      await h.tick();
      expect(arcs(h)).toBe(0);
      expect(h.segmentCount()).toBe(1);
      expect(h.app.ui.getSnapshot().unit).toBe(unit);
    }

    // Discarded before a frame has told the shell of the change.
    const h = harness();
    h.host.autosave.leftBehind = [kept()];
    await h.app.start();
    h.app.openPart(PART);
    drew(h);
    h.app.discardRecovery();
    await h.tick();
    expect(arcs(h)).toBe(0);
  });

  // Kept, it was offered back in the way of the next flange the page opened.
  test("is kept in the browser only once the user has changed it", async () => {
    const h = harness();
    await h.app.start();
    h.app.openPart(PART);
    await h.tick();
    await h.elapse();
    expect(h.host.autosave.saves).toBe(0);
    h.enter("L", "0,0", "100,50", "");
    await h.tick();
    await h.elapse();
    expect(h.host.autosave.saves).toBe(1);
    expect(h.decode(h.host.autosave.record)).toContain("CIRCLE");
  });

  test("does not change the unit kept for the user's next drawing", async () => {
    const h = harness();
    h.host.settings.kept = { unit: "mm" };
    await h.app.start();
    h.app.openPart(commands(DEFAULTS.in));
    await h.tick();
    expect(h.app.ui.getSnapshot().unit).toBe("in");
    // Another setting is kept, and the user's unit with it.
    h.app.setTheme("light");
    expect(h.host.settings.kept).toMatchObject({ theme: "light", unit: "mm" });
    // A unit the user sets is theirs, the part's own too.
    h.enter("UNITS", "CM");
    await h.tick();
    expect(h.host.settings.kept.unit).toBe("cm");
    h.enter("UNITS", "IN");
    await h.tick();
    expect(h.host.settings.kept.unit).toBe("in");
  });
});

// ADR-0043: events by name, and nothing of the drawing.
describe("what is counted", () => {
  test("the first change the user makes, once, and an export", async () => {
    const h = harness();
    await h.app.start();
    await h.tick();
    expect(h.host.counted).toEqual([]);
    h.enter("L", "0,0", "100,50", "");
    await h.tick();
    h.enter("C", "10,10", "5");
    await h.tick();
    expect(h.host.counted).toEqual(["first-draw"]);
    h.enter("DXFOUT");
    await h.tick();
    expect(h.host.counted).toEqual(["first-draw", "export"]);
  });

  test("a file opened or a link's part is no first drawing; a change to it is", async () => {
    const h = harness();
    h.host.files.fileToPick = { name: "plan.dxf", bytes: encode(cleanFile) };
    h.enter("OPEN");
    await h.tick();
    expect(h.host.counted).toEqual([]);

    const linked = harness();
    await linked.app.start();
    linked.app.openPart(commands(DEFAULTS.mm));
    await linked.tick();
    expect(linked.host.counted).toEqual([]);
    linked.enter("C", "0,0", "5");
    await linked.tick();
    expect(linked.host.counted).toEqual(["first-draw"]);
  });

  test("taking a link's part back is no first drawing; a change after it is", async () => {
    const h = harness();
    await h.app.start();
    h.app.openPart(commands(DEFAULTS.mm));
    await h.tick();
    h.enter("U");
    await h.tick();
    expect(h.host.counted).toEqual([]);
    h.enter("C", "0,0", "5");
    await h.tick();
    expect(h.host.counted).toEqual(["first-draw"]);
  });

  test("an export the browser refused is not one", async () => {
    const h = harness();
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    h.enter("L", "0,0", "100,50", "");
    h.host.files.refusal = new Error("disk full");
    h.enter("DXFOUT");
    await h.tick();
    vi.restoreAllMocks();
    expect(h.host.counted).not.toContain("export");
  });
});
