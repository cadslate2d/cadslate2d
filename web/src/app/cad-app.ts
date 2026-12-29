// The application object: one engine session, one UI store, one frame loop.
// React components and the canvas binding talk to the engine only through it.
import {
  Dirty,
  HostRequest,
  KeyAction,
  SnapshotStatus,
  type CadEngine,
  type DocumentFormat,
} from "../cad/engine";
import { FrameLoop, type ScheduleFrame } from "./frame-loop";
import { pauseState, type Macro, type MacroStep, type PausedMacro } from "./macro";
import {
  browserHost,
  isNamedAs,
  lacksClick,
  type AutosaveRecord,
  type FileTarget,
  type HostServices,
  type Settings,
  type Theme,
} from "./host-services";
import {
  PICTURE_ACCEPT,
  PICTURE_SIDE,
  PICTURE_SIDE_MAX,
  PICTURE_SIDE_MIN,
  isPdf,
  makePagePicture,
  makePicture,
  type MadePicture,
  type PdfDocument,
} from "./pictures";
import { UiStore } from "./ui-store";
import type { Run } from "../flange/flange";

const RENDER_FLAGS = Dirty.Scene | Dirty.Overlay | Dirty.View;

/** What the log says first when the browser refuses a request's file (#410). */
const FILE_REFUSED: Record<HostRequest, string> = {
  [HostRequest.None]: "That could not be done",
  [HostRequest.OpenFile]: "The file could not be opened",
  [HostRequest.ExportFile]: "The drawing was not saved",
  [HostRequest.SaveFile]: "The drawing was not saved",
  [HostRequest.Settings]: "The settings could not be opened",
  [HostRequest.Plot]: "The plot was not saved",
  [HostRequest.InsertFile]: "The file could not be inserted",
  [HostRequest.WriteBlock]: "The block was not written",
  [HostRequest.NewDrawing]: "A new drawing could not be started",
  [HostRequest.OpenBrief]: "The brief could not be read",
  [HostRequest.ImageFile]: "The picture could not be attached",
};

/** The long side of a page's thumbnail in the page dialog, in pixels. */
const THUMBNAIL_SIDE = 240;

/** A longest side for pictures the engine holds: a whole number of pixels within the bounds. */
function pictureSideWithin(pixels: number): number {
  const whole = Number.isFinite(pixels) ? Math.round(pixels) : PICTURE_SIDE;
  return Math.min(PICTURE_SIDE_MAX, Math.max(PICTURE_SIDE_MIN, whole));
}

/** Why the browser refused, in its own words, without a full stop of its own. */
function refusal(error: unknown): string {
  const words = error instanceof Error ? error.message || error.name : String(error);
  return words.trim().replace(/\.+$/, "");
}
/** What OPEN and INSERT offer to pick (#318, #585): the format is read from the bytes. */
const DRAWING_ACCEPT = ".dxf,.dwg";
/** What FLOORPLAN's File offers to pick (#281): a brief, as JSON. */
const BRIEF_ACCEPT = ".json,application/json";
const DXF_MIME_TYPE = "application/dxf";
const DWG_MIME_TYPE = "application/acad";
const PDF_MIME_TYPE = "application/pdf";
const DEFAULT_FILE_NAME = "drawing.dxf";
const RECOVERED_FILE_NAME = "recovered.dxf";
/** The name a file of `format` is saved under: the drawing's, with the format's extension (#319). */
function nameFor(documentName: string | undefined, format: DocumentFormat): string {
  const extension = format === "dxf" ? "dxf" : "dwg";
  const stem = (documentName ?? DEFAULT_FILE_NAME).replace(/\.(dxf|dwg)$/i, "");
  return `${stem}.${extension}`;
}

/** How long after the last change the drawing is kept (ADR-0019). */
export const AUTOSAVE_DELAY_MS = 1000;
/** The least that pause may be. */
export const AUTOSAVE_DELAY_MIN_MS = 100;

/** How many times the pointer has rested, and where, in canvas pixels, it last did. */
export interface PointerRests {
  readonly count: number;
  readonly at: { readonly x: number; readonly y: number } | undefined;
}

/**
 * How long the pointer must stay still to rest on a point (#220): object
 * snap tracking acquires the snap point it rests on. The engine keeps no
 * clock; the app times the rest and tells it.
 */
export const POINTER_REST_MS = 400;
/**
 * Records the snapshot writes per slice (ADR-0024): about ten milliseconds
 * of a large drawing, so the frames between slices are kept.
 */
export const SNAPSHOT_SLICE = 2000;

/** Runs `callback` after `ms`; returns what cancels it. `setTimeout`, injectable for tests. */
export type Timer = (callback: () => void, ms: number) => () => void;
const browserTimer: Timer = (callback, ms) => {
  const id = setTimeout(callback, ms);
  return () => clearTimeout(id);
};

export const DISCARD_CHANGES_MESSAGE =
  "The current drawing has changes that have not been exported. Discard them?";

/** A save the user has yet to go ahead with, and what they know the file would lose. */
interface AskedSave {
  readonly ask: boolean;
  readonly format: DocumentFormat;
  readonly losses: readonly string[];
}

export interface CadAppOptions {
  readonly schedule?: ScheduleFrame;
  readonly host?: HostServices;
  readonly timer?: Timer;
  readonly autosaveDelay?: number;
}

/** What the settings panel shows and changes; the engine's part of the settings is in the UI snapshot. */
export interface SettingsSnapshot {
  /** Whether the panel is open: SETTINGS opens it. */
  readonly open: boolean;
  readonly theme: Theme;
  readonly autosaveDelayMs: number;
  /** The longest side a picture is made at, in pixels (ADR-0042 §3). */
  readonly pictureSide: number;
}

/** The settings as the panel shows them (#186): an external store React subscribes to, like the UI state. */
export class SettingsStoreView {
  #snapshot: SettingsSnapshot;
  readonly #listeners = new Set<() => void>();

  constructor(snapshot: SettingsSnapshot) {
    this.#snapshot = snapshot;
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  readonly getSnapshot = (): SettingsSnapshot => this.#snapshot;

  set(changes: Partial<SettingsSnapshot>): void {
    this.#snapshot = { ...this.#snapshot, ...changes };
    this.#listeners.forEach((listener) => listener());
  }
}

export class CadApp {
  readonly engine: CadEngine;
  readonly ui = new UiStore();
  readonly loop: FrameLoop;
  readonly #host: HostServices;
  readonly #timer: Timer;
  #autosaveDelay: number;
  /** The settings panel's state: the theme and the delay are the host's, kept here (#186). */
  readonly settings: SettingsStoreView;
  /** The settings as last kept, so they are written only when one changes. */
  #keptSettings: Settings | undefined;
  /** Draws a frame. Set while a canvas is attached. */
  #render: (() => void) | undefined;
  /** The revision last kept, so an unchanged drawing is not written again. */
  #keptRevision: number | undefined;
  /** The newest keep, settled: the next waits for it (#407). */
  #keeping: Promise<void> = Promise.resolve();
  /** How many keeps are under way or waiting. */
  #keepsUnderWay = 0;
  /** Cancels the pending autosave, while one is pending. */
  #cancelAutosave: (() => void) | undefined;
  /** The autosave found on start, while the user has not decided about it. */
  #recoverable: AutosaveRecord | undefined;
  /** The file the drawing came from or last went to, where the browser can write back. */
  #target: FileTarget | undefined;
  /** Counts the drawings put in one another's place: a save knows whether its own is still here. */
  #document = 0;
  /** The saves of this drawing under way, settled; none, and nothing of it is being written. */
  #saving: Promise<unknown> | undefined;
  /** Counts the saves asked for: the newest one done says which file is the drawing's. */
  #savesAsked = 0;
  #newestSaved = 0;
  /** Whether the save the export warning asked about must ask where. */
  /** The save a warning is asking about (DESIGN §24.2): whether it asks where, and its format. */
  #pendingSave: AskedSave | undefined;
  /** The save the browser wants a click for, while the user is asked for one. */
  #saveToRepeat: AskedSave | undefined;
  /** When the drawing was last kept, for the failure dialog. */
  #keptAt: number | undefined;
  /** The engine has panicked (#176): nothing reaches it any more. */
  #failed = false;
  /** Cancels the pending pointer rest, while the pointer is moving. */
  #cancelRest: (() => void) | undefined;
  /** A menu macro waiting for the user's answer (ADR-0034). */
  #paused: PausedMacro | undefined;
  /** Pointer rests told to the engine so far, and where the last was: what a test waits for. */
  #rests: PointerRests = { count: 0, at: undefined };
  /** Where the pointer was last moved to, in canvas pixels. */
  #pointerAt: { x: number; y: number } | undefined;
  /** The PDF whose page the user is choosing (#528), and what hears the choice. */
  #pageChoice:
    { pdf: PdfDocument; name: string; answer: (page: number | undefined) => void } | undefined;

  /**
   * A part a link asked for, waiting while a kept drawing is offered back,
   * and the revision it waits at: it is drawn on that drawing or not at all.
   */
  #part: { readonly runs: readonly Run[]; readonly at: number } | undefined;
  /** The revision that part made: a change past it is the user's. */
  #partRevision: number | undefined;
  /** The unit that part brought, and the user's own, which stays the one kept. */
  #partUnit: { readonly drawn: string; readonly own: string } | undefined;
  #hasDrawn = false;

  constructor(engine: CadEngine, options: CadAppOptions = {}) {
    this.engine = engine;
    this.#host = options.host ?? browserHost;
    this.#timer = options.timer ?? browserTimer;
    this.#autosaveDelay = options.autosaveDelay ?? AUTOSAVE_DELAY_MS;
    this.settings = new SettingsStoreView({
      open: false,
      theme: "dark",
      autosaveDelayMs: this.#autosaveDelay,
      pictureSide: PICTURE_SIDE,
    });
    this.loop = new FrameLoop(
      (sample) => {
        this.#pointerAt = { x: sample.x, y: sample.y };
        this.#awaitRest();
        return engine.pointerMove(sample.x, sample.y, sample.modifiers);
      },
      (dirty) => this.#onFrame(dirty),
      options.schedule ?? ((callback) => requestAnimationFrame(callback)),
    );
    engine.onFailure = (message) => this.#fail(message);
    this.ui.refresh(engine);
  }

  /** Starts timing a rest of the pointer afresh; when it rests, the engine is told. */
  #awaitRest(): void {
    this.#cancelRest?.();
    this.#cancelRest = this.#timer(() => {
      this.#cancelRest = undefined;
      this.#rests = { count: this.#rests.count + 1, at: this.#pointerAt };
      if (!this.#failed) this.loop.invalidate(this.engine.pointerRest());
    }, POINTER_REST_MS);
  }

  /**
   * How many times the pointer has rested. A browser may run timers and
   * frames late, so a test waits for a rest to be told rather than for a
   * time to pass.
   */
  get rests(): PointerRests {
    return this.#rests;
  }

  /** Whether the engine has stopped. Everything the app is asked afterwards is declined. */
  get failed(): boolean {
    return this.#failed;
  }

  /** Loads the page afresh: a new engine, and the kept drawing offered back (ADR-0019). */
  reload(): void {
    this.#host.reload();
  }

  /**
   * The engine panicked in some call. The frame loop stops, the autosave is
   * never written again — what it holds is the drawing as last kept, and
   * the dialog says so — and every entry point declines from now on.
   */
  #fail(message: string): void {
    if (this.#failed) return;
    this.#failed = true;
    this.#cancelAutosave?.();
    this.#cancelAutosave = undefined;
    this.loop.stop();
    this.ui.setFailure({ message, keptAt: this.#keptAt });
  }

  /** Registers the function that draws a frame; returns a function that removes it. */
  setRenderer(render: () => void): () => void {
    this.#render = render;
    this.loop.invalidate(RENDER_FLAGS);
    return () => {
      if (this.#render === render) this.#render = undefined;
    };
  }

  /** One completed command-line entry. Rust interprets it. */
  submitText(text: string): void {
    if (this.#failed) return;
    this.loop.flushPointerMove();
    this.#afterInput(this.engine.submitText(text));
  }

  /** Starts a command from the UI. It is not a shortcut around the command line: Rust echoes and runs it. */
  invoke(name: string): void {
    if (this.#failed) return;
    this.loop.flushPointerMove();
    this.#afterInput(this.engine.invoke(name));
  }

  /**
   * Runs a command with its answers, exactly as if each had been typed: a
   * panel's button is a macro over the command line, never a second path
   * into the drawing (DESIGN §5, §15). The log shows every step.
   *
   * Each answer moves the command on to its next question. One the command
   * refuses leaves it asking the same again, and the answers after it were
   * meant for later questions: typed there, a layer's name became a
   * lineweight and the command was left open. So a refused answer ends the
   * script and cancels the command; the log says why.
   */
  run(name: string, ...answers: readonly string[]): void {
    this.#paused = undefined;
    this.invoke(name);
    for (const answer of answers) {
      const before = this.ui.getSnapshot();
      if (before.command === undefined) return;
      this.submitText(answer);
      const after = this.ui.getSnapshot();
      if (after.command === before.command && after.prompt === before.prompt) {
        this.key(KeyAction.Escape);
        return;
      }
    }
  }

  /**
   * Runs a menu's macro (ADR-0034): the command, then each step typed. At a
   * pause the rest waits for the user's own answer, and goes on once the
   * command asks something else; it is dropped if the command ends or
   * another starts.
   */
  runMacro(macro: Macro): void {
    this.#paused = undefined;
    this.invoke(macro.command);
    this.#type(macro.steps ?? []);
  }

  /** Types `steps` until the next pause, which is then remembered. */
  #type(steps: readonly MacroStep[]): void {
    for (const [index, step] of steps.entries()) {
      if (typeof step === "string") {
        this.submitText(step);
        continue;
      }
      const { command, prompt } = this.ui.getSnapshot();
      const paused: PausedMacro = {
        command,
        prompt,
        kind: step.pause,
        rest: steps.slice(index + 1),
      };
      // A selection already made: the command does not ask, and the macro goes on.
      if (pauseState(paused, { command, prompt }) === "resume") continue;
      this.#paused = paused;
      return;
    }
  }

  /** A paused macro, after the UI state was refreshed: on, waiting, or dropped. */
  #resumeMacro(): void {
    const paused = this.#paused;
    if (!paused) return;
    switch (pauseState(paused, this.ui.getSnapshot())) {
      case "wait":
        return;
      case "drop":
        this.#paused = undefined;
        return;
      case "resume":
        this.#paused = undefined;
        this.#type(paused.rest);
    }
  }

  key(action: KeyAction): void {
    if (this.#failed) return;
    this.loop.flushPointerMove();
    this.#afterInput(this.engine.key(action));
  }

  historyPrevious(): string | undefined {
    if (this.#failed) return undefined;
    return this.engine.historyPrevious();
  }

  historyNext(): string | undefined {
    if (this.#failed) return undefined;
    return this.engine.historyNext();
  }

  dispose(): void {
    this.#cancelAutosave?.();
    this.#render = undefined;
    this.engine.dispose();
  }

  // ── autosave and recovery (DESIGN §25; ADR-0019) ──

  /**
   * Gives the engine and the shell what the browser kept (#186), then
   * looks for a drawing kept in the browser that no file holds — the work
   * of a tab that closed, a browser that crashed — and offers it.
   */
  async start(): Promise<void> {
    this.#restoreSettings();
    await this.#offerLeftBehind();
  }

  /** Offers the newest drawing a tab no longer open left behind; whether there was one. */
  async #offerLeftBehind(): Promise<boolean> {
    const record = await this.#host.autosave.load().catch(() => undefined);
    if (!record) return false;
    this.#recoverable = record;
    this.#offerRecovery(record);
    return true;
  }

  // ── settings (#186) ──

  /** What the browser kept, given to the engine in one call and to the shell. */
  #restoreSettings(): void {
    const kept = this.#host.settings.load();
    const current = this.ui.getSnapshot();
    const theme = kept.theme ?? "dark";
    this.#autosaveDelay = kept.autosaveDelayMs ?? this.#autosaveDelay;
    // The page first: whoever hears of the new theme reads its colours there.
    this.#host.applyTheme(theme);
    this.settings.set({
      theme,
      autosaveDelayMs: this.#autosaveDelay,
      pictureSide: pictureSideWithin(kept.pictureSide ?? PICTURE_SIDE),
    });
    if (!this.#failed) {
      const dirty = this.engine.restoreSettings(
        kept.toggles ?? current.toggles,
        kept.unit ?? current.unit,
        kept.aliases ?? current.userAliases,
      );
      this.loop.invalidate(dirty);
      this.ui.refresh(this.engine);
    }
    this.#keptSettings = this.#currentSettings();
  }

  #currentSettings(): Settings {
    const ui = this.ui.getSnapshot();
    const shell = this.settings.getSnapshot();
    return {
      toggles: ui.toggles,
      unit: this.#partUnit?.own ?? ui.unit,
      aliases: ui.userAliases,
      autosaveDelayMs: shell.autosaveDelayMs,
      theme: shell.theme,
      pictureSide: shell.pictureSide,
    };
  }

  /** Writes the settings when one has changed since they were last kept. */
  #keepSettings(): void {
    const kept = this.#keptSettings;
    if (!kept) return;
    // Another unit since is the user's choice, or a file's, and is kept.
    if (this.ui.getSnapshot().unit !== this.#partUnit?.drawn) this.#partUnit = undefined;
    const current = this.#currentSettings();
    const same =
      current.toggles === kept.toggles &&
      current.unit === kept.unit &&
      current.aliases === kept.aliases &&
      current.autosaveDelayMs === kept.autosaveDelayMs &&
      current.theme === kept.theme &&
      current.pictureSide === kept.pictureSide;
    if (same) return;
    this.#keptSettings = current;
    this.#host.settings.save(current);
  }

  openSettings(): void {
    this.settings.set({ open: true });
  }

  closeSettings(): void {
    this.settings.set({ open: false });
  }

  setTheme(theme: Theme): void {
    // The page first: the canvas re-reads its palette from the page's tokens
    // as soon as the setting changes, and must find the new theme's there.
    this.#host.applyTheme(theme);
    this.settings.set({ theme });
    this.#keepSettings();
  }

  /** The pause after a change before the drawing is kept, in milliseconds; never less than `AUTOSAVE_DELAY_MIN_MS`. */
  setAutosaveDelay(ms: number): void {
    const delay = Math.max(AUTOSAVE_DELAY_MIN_MS, Math.round(ms));
    this.#autosaveDelay = delay;
    this.settings.set({ autosaveDelayMs: delay });
    this.#keepSettings();
  }

  /** The longest side a picture is made at (ADR-0042 §3), within what the engine takes. */
  setPictureSide(pixels: number): void {
    if (!Number.isFinite(pixels) || pixels <= 0) return;
    this.settings.set({ pictureSide: pictureSideWithin(pixels) });
    this.#keepSettings();
  }

  /**
   * Draws the part a link asked for, once the app has started. While a kept
   * drawing is offered back it waits, and the offer says so. Discarded, the
   * part is drawn; recovered, the user has their drawing.
   */
  openPart(part: readonly Run[]): void {
    if (this.#failed) return;
    if (this.#recoverable) {
      this.#part = { runs: part, at: this.engine.uiState().revision };
      this.#offerRecovery(this.#recoverable);
      return;
    }
    const own = this.ui.getSnapshot().unit;
    for (const [command, ...answers] of part) this.run(command, ...answers);
    this.run("ZOOM", "Extents");
    this.#partRevision = this.engine.uiState().revision;
    this.#partUnit = { drawn: this.ui.getSnapshot().unit, own };
  }

  #offerRecovery({ name, savedAt }: AutosaveRecord): void {
    this.ui.setRecovery({ name, savedAt, partWaits: this.#part !== undefined });
  }

  /** The user drew or opened something meanwhile: the part would land in it, so it is let go. */
  #dropOvertakenPart(): void {
    if (!this.#part || this.engine.uiState().revision === this.#part.at) return;
    this.#part = undefined;
    if (this.#recoverable) this.#offerRecovery(this.#recoverable);
  }

  /**
   * Recovering is a normal open: the kept drawing replaces the current one,
   * once its unsaved changes may go; until they may, the offer stays (#578).
   * One that cannot be read leaves the drawing, its file, and the offer as
   * they were, and the log says why (#575).
   */
  recover(): void {
    const record = this.#recoverable;
    if (!record || this.#failed) {
      this.#endRecovery();
      return;
    }
    if (!this.#mayReplaceDrawing()) return;
    const name = record.name ?? RECOVERED_FILE_NAME;
    const dirty = this.engine.recoverDrawing(
      record.bytes,
      name,
      record.format,
      record.losses ?? [],
    );
    this.loop.invalidate(dirty);
    if ((dirty & Dirty.Scene) === 0) return;
    this.#endRecovery();
    this.#replaced();
    // A record from before the format was kept may be of a DWG: its file is
    // written back only when it is named as what would be written (#575).
    // One whose name is not its file's was kept while the drawing went from
    // one file to another: which is meant, nothing says, and SAVE asks.
    const { documentFormat } = this.engine.uiState();
    this.#target =
      record.handle?.name === name && isNamedAs(name, documentFormat)
        ? { name, handle: record.handle }
        : undefined;
    // What was recovered is still unexported: it stays recoverable, and is
    // this tab's to keep from now on.
    this.#cancelAutosave?.();
    this.#keptRevision = this.engine.uiState().revision;
    void this.#host.autosave.adopt().catch(() => undefined);
  }

  /** The offer is answered, and a part that waited for the answer is let go. */
  #endRecovery(): void {
    this.#part = undefined;
    this.#recoverable = undefined;
    this.ui.setRecovery(undefined);
  }

  /**
   * The kept drawing is not wanted: it goes, and it alone — what was drawn
   * under the offer is kept apart (#577). Another left behind is offered
   * next; with none, a part that waited is drawn.
   */
  discardRecovery(): void {
    if (!this.#failed) this.#dropOvertakenPart();
    this.#recoverable = undefined;
    this.ui.setRecovery(undefined);
    void this.#discardAndGoOn();
  }

  async #discardAndGoOn(): Promise<void> {
    await this.#host.autosave.discard().catch(() => undefined);
    if (this.#failed || (await this.#offerLeftBehind())) return;
    this.#dropOvertakenPart();
    const part = this.#part;
    this.#part = undefined;
    if (part) this.openPart(part.runs);
  }

  /**
   * Counts the first change the user makes; opening a file, or a link's
   * part, is none. Nor is taking that part back: something to redo means
   * the last step was an undo, as a change leaves nothing to redo.
   */
  #countFirstDraw(): void {
    const { canUndo, canRedo } = this.ui.getSnapshot();
    if (this.#hasDrawn || !canUndo || canRedo) return;
    if (this.engine.uiState().revision === this.#partRevision) return;
    this.#hasDrawn = true;
    this.#host.count("first-draw");
  }

  #onFrame(dirty: number): void {
    // The UI state first: drawing reads it — whether lineweights are shown —
    // and must see what this frame's input changed, not the frame before's.
    if (dirty & Dirty.Ui) {
      this.ui.refresh(this.engine);
      this.#keepSettings();
      this.#resumeMacro();
      this.#dropOvertakenPart();
      this.#countFirstDraw();
    }
    if (dirty & RENDER_FLAGS) this.#render?.();
    if (dirty & Dirty.Scene) this.#scheduleAutosave();
  }

  /** After a committed change, and a pause: the drawing is kept, once. */
  #scheduleAutosave(): void {
    const state = this.engine.uiState();
    if (!state.unsavedChanges || state.revision === this.#keptRevision) return;
    // A link's part, untouched, is its link's to make again: kept, it would
    // be offered back in the way of the next one.
    if (state.revision === this.#partRevision) return;
    this.#cancelAutosave?.();
    this.#cancelAutosave = this.#timer(() => {
      this.#cancelAutosave = undefined;
      void this.#keep(false);
    }, this.#autosaveDelay);
  }

  /**
   * Keeps the drawing in the browser, `exported` when a file holds it. One
   * keep at a time (#407): the engine writes one snapshot at a time, so a
   * keep asked for while another is in slices — a save during an autosave
   * — waits for it, and reads the drawing then; the newest says last
   * whether a file holds it.
   */
  #keep(exported: boolean): Promise<void> {
    // None under way: it starts at once, its first slice with it.
    const kept =
      this.#keepsUnderWay === 0
        ? this.#keepNow(exported)
        : this.#keeping.then(() => this.#keepNow(exported));
    this.#keepsUnderWay += 1;
    this.#keeping = kept
      .catch(() => undefined)
      .finally(() => {
        this.#keepsUnderWay -= 1;
      });
    return kept;
  }

  async #keepNow(exported: boolean): Promise<void> {
    if (this.#failed) return;
    const state = this.engine.uiState();
    // The file goes with the name read here: a SAVEAS done while the
    // snapshot is written gives the drawing another of both (#575).
    const handle = this.#target?.handle;
    // Whether a file holds what is kept is read now, with the drawing it
    // keeps: a keep that waited may find the drawing changed since the
    // file was written (#407).
    const held = exported && !state.unsavedChanges;
    if (!held && !state.unsavedChanges) return;
    this.#keptRevision = state.revision;
    // The drawing changed while the snapshot was being written: what the
    // next pause keeps will have the change too.
    const bytes = await this.#snapshot();
    if (!bytes) {
      this.#keptRevision = undefined;
      return;
    }
    try {
      // Only a real handle survives the structured clone into storage.
      const storable =
        typeof FileSystemFileHandle !== "undefined" && handle instanceof FileSystemFileHandle;
      const savedAt = Date.now();
      await this.#host.autosave.save({
        name: state.documentName,
        handle: storable ? handle : undefined,
        format: state.documentFormat,
        losses: state.exportLosses,
        bytes,
        savedAt,
        exported: held,
      });
      this.#keptAt = savedAt;
    } catch {
      // Storage refused: the drawing is still on screen; the next change tries again.
      this.#keptRevision = undefined;
    }
  }

  /**
   * The drawing as DXF, written a slice per turn of the event loop
   * (ADR-0024), so frames are drawn between; `undefined` when the drawing
   * changed meanwhile, or the engine stopped.
   */
  #snapshot(): Promise<Uint8Array | undefined> {
    this.engine.snapshotBegin();
    return new Promise((resolve) => {
      const slice = () => {
        if (this.#failed) {
          resolve(undefined);
          return;
        }
        switch (this.engine.snapshotStep(SNAPSHOT_SLICE)) {
          case SnapshotStatus.Running:
            this.#timer(slice, 0);
            return;
          case SnapshotStatus.Done:
            resolve(this.engine.snapshotBytes());
            return;
          case SnapshotStatus.Changed:
            resolve(undefined);
        }
      };
      slice();
    });
  }

  #afterInput(dirty: number): void {
    // The next keystroke may arrive before the next frame: what it means —
    // whether Space submits — must follow this input, not the frame before.
    if (dirty & Dirty.Ui) {
      this.ui.refresh(this.engine);
      this.#resumeMacro();
    }
    this.loop.invalidate(dirty);
    // Handled now rather than on the next frame: opening a file picker must
    // happen while the browser still counts the key press as a user gesture.
    if (dirty & Dirty.Host) void this.#serveHostRequest(this.engine.takeHostRequest());
  }

  /**
   * Serves what a command asked of the browser. When the browser refuses
   * to write or read a file — a full disk, a permission taken back — the
   * log says so (#410), and nothing is marked saved.
   */
  async #serveHostRequest(request: { kind: HostRequest; format?: DocumentFormat }): Promise<void> {
    await this.#refusedSays(FILE_REFUSED[request.kind], () => this.#serve(request));
  }

  /** Runs `work`, and puts in the log what the browser refused of it, after `what`. */
  async #refusedSays(what: string, work: () => Promise<void>): Promise<void> {
    try {
      await work();
    } catch (error) {
      if (this.#failed) return;
      // The log says it for the user; the console keeps the trace, for
      // whoever finds it was not the browser at all.
      console.error(error);
      this.#afterInput(this.engine.notify(`${what}: ${refusal(error)}.`));
    }
  }

  async #serve(request: { kind: HostRequest; format?: DocumentFormat }): Promise<void> {
    switch (request.kind) {
      case HostRequest.OpenFile:
        return this.#openFile();
      case HostRequest.ExportFile:
        return this.#save(true, request.format ?? "dxf");
      case HostRequest.SaveFile:
        return this.#saveToItsFile();
      case HostRequest.Settings:
        this.openSettings();
        return;
      case HostRequest.Plot:
        return this.#plot();
      case HostRequest.InsertFile:
        return this.#insertFile();
      case HostRequest.WriteBlock:
        return this.#writeBlock();
      case HostRequest.NewDrawing:
        return this.#newDrawing();
      case HostRequest.OpenBrief:
        return this.#openBrief();
      case HostRequest.ImageFile:
        return this.#attachPicture();
      case HostRequest.None:
        return;
    }
  }

  /** INSERT's file (#222): picked, read, and handed to the waiting command; none, and it gives up. */
  async #insertFile(): Promise<void> {
    const file = await this.#host.files.open(DRAWING_ACCEPT);
    this.loop.invalidate(
      file ? this.engine.insertDrawing(file.bytes, file.name) : this.engine.key(KeyAction.Escape),
    );
    this.ui.refresh(this.engine);
  }

  /**
   * FLOORPLAN's spec file (#281): picked, read, and typed in as the brief
   * the command is waiting for, through the command line like any answer;
   * none, and it gives up.
   */
  async #openBrief(): Promise<void> {
    const file = await this.#host.files.open(BRIEF_ACCEPT);
    this.loop.invalidate(
      file
        ? this.engine.submitText(new TextDecoder().decode(file.bytes))
        : this.engine.key(KeyAction.Escape),
    );
    this.ui.refresh(this.engine);
  }

  /**
   * IMAGEATTACH's or IMAGE Reload's picture (ADR-0042 §3, #525): picked,
   * made — at most the longest side the settings say, a JPEG or an opaque
   * PNG — and handed to the waiting command; none, and it gives up. One the
   * browser cannot read gives up too, and the log says why.
   */
  async #attachPicture(): Promise<void> {
    const giveUp = () => {
      this.loop.invalidate(this.engine.key(KeyAction.Escape));
      this.ui.refresh(this.engine);
    };
    let picture: MadePicture | undefined;
    try {
      picture = await this.pickPicture();
    } catch (error) {
      giveUp();
      throw error;
    }
    if (!picture) return giveUp();
    this.loop.invalidate(this.engine.attachPicture(picture.bytes, picture.name));
    this.ui.refresh(this.engine);
  }

  /**
   * A picture the user picks — or a page of a PDF — made as the host makes
   * every one (ADR-0042 §3), at most the longest side the settings say and
   * `most`: for an image command, or for a request to the AI (#529). None
   * when they pick none; rejects when the browser cannot read it.
   */
  async pickPicture(most = PICTURE_SIDE_MAX): Promise<MadePicture | undefined> {
    const file = await this.#host.files.open(PICTURE_ACCEPT);
    if (!file) return undefined;
    const side = Math.min(most, pictureSideWithin(this.settings.getSnapshot().pictureSide));
    return isPdf(file.bytes)
      ? this.#pagePicture(file.name, file.bytes, side)
      : makePicture(file, this.#host.pictures, side);
  }

  /**
   * A page of the PDF `bytes` hold as a picture (ADR-0042 §3, #528): the
   * one page there is, or the one the user picks; none when they do not.
   */
  async #pagePicture(
    name: string,
    bytes: Uint8Array,
    side: number,
  ): Promise<MadePicture | undefined> {
    const pdf = await this.#host.pdf.open(bytes);
    try {
      const page = pdf.pages === 1 ? 1 : await this.#choosePage(pdf, name);
      return page === undefined ? undefined : await makePagePicture(pdf, name, page, side);
    } finally {
      pdf.close();
    }
  }

  /** The page the user picks of `pdf`, in the page dialog; none when they cancel. */
  #choosePage(pdf: PdfDocument, name: string): Promise<number | undefined> {
    // One dialog: a choice still open, a command's or a request's, gives up.
    this.#endPageChoice(undefined);
    return new Promise((answer) => {
      this.#pageChoice = { pdf, name, answer };
      this.ui.setPdfPages({ name, pages: pdf.pages, page: 1, thumbnail: undefined });
      void this.#drawThumbnail(1);
    });
  }

  /** The thumbnail of `page` in the page dialog, once drawn, if it is still the page shown. */
  async #drawThumbnail(page: number): Promise<void> {
    const choice = this.#pageChoice;
    if (!choice || typeof URL.createObjectURL !== "function") return;
    let url: string | undefined;
    try {
      const drawn = await choice.pdf.page(page, THUMBNAIL_SIDE);
      try {
        const bytes = await drawn.jpeg(drawn.width, drawn.height);
        url = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "image/jpeg" }));
      } finally {
        drawn.close();
      }
    } catch {
      return; // No thumbnail: the page can still be chosen by its number.
    }
    const shown = this.ui.getSnapshot().pdfPages;
    if (this.#pageChoice !== choice || !shown || shown.page !== page) {
      URL.revokeObjectURL(url);
      return;
    }
    if (shown.thumbnail) URL.revokeObjectURL(shown.thumbnail);
    this.ui.setPdfPages({ ...shown, thumbnail: url });
  }

  /** Shows page `page` in the page dialog (#528), within the document's pages. */
  showPdfPage(page: number): void {
    const shown = this.ui.getSnapshot().pdfPages;
    if (!shown || !Number.isFinite(page)) return;
    const within = Math.min(shown.pages, Math.max(1, Math.round(page)));
    if (within === shown.page) return;
    if (shown.thumbnail) URL.revokeObjectURL(shown.thumbnail);
    this.ui.setPdfPages({ ...shown, page: within, thumbnail: undefined });
    void this.#drawThumbnail(within);
  }

  /** Attaches the page the dialog shows (#528). */
  choosePdfPage(): void {
    this.#endPageChoice(this.ui.getSnapshot().pdfPages?.page);
  }

  /** Attaches no page: the command waiting for one gives up. */
  cancelPdfPage(): void {
    this.#endPageChoice(undefined);
  }

  #endPageChoice(page: number | undefined): void {
    const choice = this.#pageChoice;
    this.#pageChoice = undefined;
    const shown = this.ui.getSnapshot().pdfPages;
    if (shown?.thumbnail) URL.revokeObjectURL(shown.thumbnail);
    this.ui.setPdfPages(undefined);
    choice?.answer(page);
  }

  /** WBLOCK's file (#222): saved where the user chooses. */
  async #writeBlock(): Promise<void> {
    const file = this.engine.takeBlockFile();
    if (file) await this.#host.files.saveAs(file.name, file.text, DXF_MIME_TYPE, "dxf");
  }

  /**
   * Whether another drawing may take this one's place: what puts one there
   * asks here first, and the user says whether unsaved changes may go.
   */
  #mayReplaceDrawing(): boolean {
    return !this.engine.uiState().unsavedChanges || this.#host.confirm(DISCARD_CHANGES_MESSAGE);
  }

  /**
   * File › New (#245): an empty drawing, once unsaved work may go. Nothing
   * of it is left to recover, so what was kept of it goes too, and there is
   * no file to save back to.
   */
  async #newDrawing(): Promise<void> {
    if (!this.#mayReplaceDrawing()) return;
    this.loop.invalidate(this.engine.newDrawing());
    this.ui.refresh(this.engine);
    this.#replaced();
    this.#target = undefined;
    this.#cancelAutosave?.();
    this.#keptRevision = undefined;
    await this.#host.autosave.clear().catch(() => undefined);
  }

  async #openFile(): Promise<void> {
    if (!this.#mayReplaceDrawing()) return;
    const [document, { revision }] = [this.#document, this.engine.uiState()];
    const file = await this.#host.files.open(DRAWING_ACCEPT);
    if (!file || this.#failed) return;
    // The dialog and a slow read take a while: what the user agreed to let
    // go was the drawing as it was then. Changed since, or another in its
    // place, it is asked about again.
    const same = document === this.#document && revision === this.engine.uiState().revision;
    if (!same && !this.#mayReplaceDrawing()) return;
    const dirty = this.engine.loadDrawing(file.bytes, file.name);
    this.loop.invalidate(dirty);
    // A file that cannot be read leaves the drawing as it was (#406): it
    // is not the drawing's file, and what was kept of the drawing stays.
    if ((dirty & Dirty.Scene) === 0) return;
    this.#replaced();
    this.#target = file.target;
    // The opened file holds the drawing: whatever was kept before is replaced.
    this.#cancelAutosave?.();
    await this.#keep(true);
  }

  /**
   * Another drawing is in the place of the one there was. A save of that one
   * may still be under way: it is not this one's, whose own must not wait
   * for it — the browser would no longer count the key press that asked.
   */
  #replaced(): void {
    this.#document += 1;
    this.#saving = undefined;
    this.cancelSaveAgain();
    this.cancelExport();
  }

  /**
   * SAVE: to the drawing's file, in the format it came in (#319). Which file
   * that is, a save of it under way may be about to say: this one waits for
   * it, and writes the drawing as it is then (#574).
   */
  async #saveToItsFile(): Promise<void> {
    const document = this.#document;
    while (this.#saving) {
      await this.#saving;
      // The drawing asked about gave its place to another meanwhile.
      if (this.#failed || document !== this.#document) return;
    }
    await this.#save(false, this.engine.uiState().documentFormat);
  }

  /**
   * Saves the drawing as `format`: back to its file when the browser can
   * and `ask` is not set (SAVE), otherwise to a file the user chooses
   * (SAVEAS, DXFOUT), which is a download where the browser has no picker
   * (DESIGN §25.3).
   *
   * What the file would lose is asked about before it is written, but for
   * the losses `accepted` already: the drawing may have changed since the
   * user went ahead with those, and what it has come to lose is not theirs.
   */
  async #save(
    ask: boolean,
    format: DocumentFormat,
    accepted: readonly string[] = [],
    clicked = false,
  ): Promise<void> {
    const state = this.engine.uiState();
    // DESIGN §24.2: never imply a lossless round trip when content was
    // skipped — by the import, or by the format (#319). The warning names
    // what the file will lose; the user decides.
    const losses = [...state.exportLosses, ...this.engine.exportLosses(format)];
    if (losses.some((loss) => !accepted.includes(loss))) {
      this.#pendingSave = { ask, format, losses };
      this.ui.setExportWarning(losses);
      return;
    }
    await this.#performSave({ ask, format, losses }, clicked);
  }

  /**
   * The save the warning asked about: the user chose to go ahead, with the
   * losses it named and no others.
   */
  exportAnyway(): void {
    const pending = this.#pendingSave;
    this.cancelExport();
    if (!pending || this.#failed) return;
    void this.#refusedSays(FILE_REFUSED[HostRequest.SaveFile], () =>
      this.#save(pending.ask, pending.format, pending.losses),
    );
  }

  /** The export the warning asked about: the user chose not to. */
  cancelExport(): void {
    this.#pendingSave = undefined;
    this.ui.setExportWarning(undefined);
  }

  /**
   * The save the browser would not start without a click: this is one, so
   * its picker or its question about the file can be shown now. Refused
   * again, it is not the click that was missing, and the log says why. The
   * drawing is written as it is now: what it has come to lose since is asked
   * about first (DESIGN §24.2).
   */
  saveAgain(): void {
    const again = this.#saveToRepeat;
    this.cancelSaveAgain();
    if (!again || this.#failed) return;
    void this.#refusedSays(FILE_REFUSED[HostRequest.SaveFile], () =>
      this.#save(again.ask, again.format, again.losses, true),
    );
  }

  /** The save the browser would not start: the user lets it go. */
  cancelSaveAgain(): void {
    this.#saveToRepeat = undefined;
    this.ui.setSaveAgain(false);
  }

  /**
   * Proposes an intent document the AI service returned (ADR-0037, #254):
   * run against a copy of the drawing, shown by the overlay, the drawing
   * untouched until Accept. `picture` is the one its request went with (#529).
   */
  propose(intent: string, picture?: MadePicture): void {
    if (this.#failed) return;
    this.loop.invalidate(this.engine.propose(intent, picture));
  }

  /** Applies the proposal as one undo step; or says why nothing was applied (#589). */
  acceptProposal(): string | undefined {
    if (this.#failed) return "The program has stopped: nothing was applied.";
    const { dirty, refused } = this.engine.acceptProposal();
    this.loop.invalidate(dirty);
    return refused;
  }

  /** Drops the proposal. */
  rejectProposal(): void {
    if (this.#failed) return;
    this.loop.invalidate(this.engine.rejectProposal());
  }

  /** Takes the import report off the screen. */
  dismissImportReport(): void {
    if (this.#failed) return;
    this.loop.invalidate(this.engine.dismissImportReport());
  }

  /**
   * PLOT: the page the engine made, offered as a PDF under the drawing's
   * name (#187) — and the layout's, when a layout is plotted (#194).
   */
  async #plot(): Promise<void> {
    const pdf = this.engine.plotPdf();
    const state = this.engine.uiState();
    const name = nameFor(state.documentName, "dxf").replace(/\.dxf$/, "");
    const file = state.paper ? `${name}-${state.space}.pdf` : `${name}.pdf`;
    if (await this.#host.files.saveAs(file, pdf, PDF_MIME_TYPE)) this.#host.count("export");
  }

  #performSave(asked: AskedSave, clicked: boolean): Promise<void> {
    const save = this.#saveNow(asked, clicked);
    const saving = Promise.allSettled([this.#saving, save]).then(() => {
      if (this.#saving === saving) this.#saving = undefined;
    });
    this.#saving = saving;
    return save;
  }

  async #saveNow({ ask, format, losses }: AskedSave, clicked: boolean): Promise<void> {
    this.#savesAsked += 1;
    const order = this.#savesAsked;
    const files = this.#host.files;
    // What is written is the drawing as it is now; the write, or the dialog
    // before it, takes a while, and the user may draw meanwhile (#574).
    const state = this.engine.uiState();
    const document = this.#document;
    const bytes = this.engine.snapshotFile(format);
    if (bytes.length === 0) {
      this.ui.refresh(this.engine);
      return;
    }
    // Saved as the engine wrote them: a DXF's bytes are in its code page,
    // Windows-1252, and decoding them as UTF-8 would lose its `—`, `²` (#358).
    const content = bytes;
    const mimeType = format === "dxf" ? DXF_MIME_TYPE : DWG_MIME_TYPE;
    // Written back only to a file of the same format: SAVEAS to another
    // format, or SAVE of a drawing whose file came in otherwise, asks where.
    const known = state.documentFormat === format ? this.#target : undefined;
    let asks = ask || !files.writesBack;
    let target: FileTarget | undefined;
    try {
      if (!asks && known && (await files.write(known, content, format))) {
        target = known;
      } else {
        asks = true;
        target = await files.saveAs(nameFor(state.documentName, format), content, mimeType, format);
      }
    } catch (error) {
      // What came before — a save it waited for, a question about the file —
      // took longer than the browser counts a key press for: a click is
      // asked for, once.
      if (clicked || !lacksClick(error) || this.#failed || document !== this.#document) throw error;
      this.#saveToRepeat = { ask: asks, format, losses };
      this.ui.setSaveAgain(true);
      return;
    }
    if (!target) return;
    this.#host.count("export");
    // Another drawing was opened meanwhile: the file is not that one's.
    if (this.#failed || document !== this.#document) return;
    // A save asked for after this one is done already: the drawing is in
    // its file, as it was then, and this one wrote an older drawing.
    if (order < this.#newestSaved) return;
    this.#newestSaved = order;
    this.cancelSaveAgain();
    this.#target = files.writesBack ? target : undefined;
    this.loop.invalidate(this.engine.markExported(target.name, format, state.revision));
    // The file holds the drawing now: a reload has nothing to recover — but
    // what was drawn while it was written, which this keeps as unexported.
    this.#cancelAutosave?.();
    void this.#keep(true);
  }
}
