import { beforeAll, describe, expect, test } from "vitest";
import {
  CadEngine,
  coreVersion,
  Dirty,
  DirtyKind,
  dirtyRanges,
  KeyAction,
  SnapshotStatus,
  STYLE_FOREGROUND,
  STYLE_RGB,
  STYLE_WEIGHT_DEFAULT,
  StyleRole,
  wasmMemory,
  type FrameBuffers,
  scenePlan,
  REGION_PAPER_WORD,
  WORDS_PER_REGION,
} from "./engine";
import { encodePng } from "../app/pictures";
import { loadEngineForTests } from "./test-support";

/** The drawing as DXF text, as the autosave and a DXF save read it. */
const snapshotDxf = (engine: CadEngine): string =>
  new TextDecoder().decode(engine.snapshotFile("dxf"));

beforeAll(loadEngineForTests);

/** An engine as the app starts it: 800×600, grid and object snaps on. */
function freshEngine(): CadEngine {
  const engine = new CadEngine();
  engine.resize(800, 600);
  return engine;
}

/** The same with the grid hidden, so overlay assertions see only what a test put there. */
function engine(): CadEngine {
  const engine = freshEngine();
  engine.key(KeyAction.ToggleGrid);
  return engine;
}

function enter(cad: CadEngine, ...lines: string[]): number {
  return lines.reduce((dirty, line) => dirty | cad.submitText(line), 0);
}

const copy = (frame: FrameBuffers) => ({
  segments: Array.from(frame.segments),
  batches: Array.from(frame.batches),
  arcs: Array.from(frame.arcs),
  arcBatches: Array.from(frame.arcBatches),
  triangles: Array.from(frame.triangles),
  triangleBatches: Array.from(frame.triangleBatches),
});
const copyScene = (cad: CadEngine) => cad.readScene(copy);
const copyOverlay = (cad: CadEngine) => cad.readOverlay(copy);
const EMPTY = {
  segments: [],
  batches: [],
  arcs: [],
  arcBatches: [],
  triangles: [],
  triangleBatches: [],
};

describe("view", () => {
  test("reports the core version", () => {
    expect(coreVersion()).toMatch(/^\d+\.\d+\.\d+$/);
  });

  test("resize flags the view, not the scene", () => {
    const dirty = new CadEngine().resize(800, 600);
    expect(dirty & Dirty.View).toBeTruthy();
    expect(dirty & Dirty.Scene).toBe(0);
  });

  test("the clip transform maps the canvas to clip space", () => {
    expect(Array.from(engine().sceneTransform())).toEqual([
      Math.fround(2 / 800),
      Math.fround(2 / 600),
      0,
      0,
    ]);
  });

  test("zooming changes the transform but not the scene revision", () => {
    const cad = engine();
    const revision = cad.sceneRevision;
    const before = Array.from(cad.sceneTransform());

    const dirty = cad.wheel(400, 300, -100, 0);

    expect(dirty & Dirty.View).toBeTruthy();
    expect(dirty & Dirty.Scene).toBe(0);
    expect(cad.sceneRevision).toBe(revision);
    expect(cad.sceneTransform()[0]).toBeGreaterThan(before[0] ?? Infinity);
  });

  test("middle-button drag pans; an ordinary move does not", () => {
    const cad = engine();
    // An ordinary move only moves the crosshair and the coordinate readout.
    expect(cad.pointerMove(10, 10, 0)).toBe(Dirty.Overlay | Dirty.Ui);

    cad.pointerDown(100, 100, 1, 0);
    const dirty = cad.pointerMove(140, 100, 0);
    cad.pointerUp(140, 100, 1, 0);

    expect(dirty & Dirty.View).toBeTruthy();
    // 40px right on an 800px canvas is 0.1 in clip space.
    expect(cad.sceneTransform()[2]).toBeCloseTo(0.1, 6);
  });

  test("unknown pointer buttons and key codes are ignored", () => {
    const cad = engine();
    expect(cad.pointerDown(0, 0, 7, 0)).toBe(0);
    expect(cad.key(99 as KeyAction)).toBe(0);
  });
});

describe("commands", () => {
  test("a new drawing has an empty scene", () => {
    expect(copyScene(engine())).toEqual(EMPTY);
  });

  test("typed LINE input commits a segment and bumps the scene revision", () => {
    const cad = engine();
    const revision = cad.sceneRevision;

    expect(enter(cad, "L", "0,0") & Dirty.Scene).toBe(0);
    expect(cad.sceneRevision).toBe(revision);

    expect(enter(cad, "100,0", "") & Dirty.Scene).toBeTruthy();
    expect(cad.sceneRevision).not.toBe(revision);

    // One segment, stored relative to the scene origin (the middle of the line).
    expect(copyScene(cad)).toEqual({
      ...EMPTY,
      segments: [-50, 0, 50, 0],
      batches: [StyleRole.Entity, 0, 1],
    });
  });

  test("a scene read says which instances changed, once, and an edit names few (ADR-0022)", () => {
    const cad = engine();
    enter(cad, "L", "0,0", "100,0", "100,50", "");
    const first = cad.readScene((frame) => Array.from(frame.dirty ?? []));
    expect(first).toEqual(
      [
        [DirtyKind.Segments, 0, 2],
        [DirtyKind.Arcs, 0, 0],
        [DirtyKind.Triangles, 0, 0],
        [DirtyKind.Images, 0, 0],
      ].flat(),
    );
    expect(cad.readScene((frame) => Array.from(frame.dirty ?? []))).toEqual([]);

    // The new line is in the same chunk as the first two, and the chunk
    // grew: the range runs from its start to the end of the buffer.
    enter(cad, "L", "0,-20", "100,-20", "");
    const after = cad.readScene(
      (frame) => frame.dirty && dirtyRanges(frame.dirty, DirtyKind.Segments),
    );
    expect(after).toEqual([[0, 3]]);
  });

  test("the snapshot in slices is the snapshot, and ends when the drawing changes (ADR-0024)", () => {
    const cad = engine();
    enter(cad, "L", "0,0", "100,0", "100,50", "0,50", "");
    enter(cad, "C", "20,20", "5");
    cad.snapshotBegin();
    let steps = 0;
    while (cad.snapshotStep(2) === SnapshotStatus.Running) steps += 1;
    expect(steps).toBeGreaterThan(0);
    expect(new TextDecoder().decode(cad.snapshotBytes())).toBe(snapshotDxf(cad));
    expect(cad.snapshotBytes().length, "taken once").toBe(0);

    cad.snapshotBegin();
    expect(cad.snapshotStep(1)).toBe(SnapshotStatus.Running);
    enter(cad, "L", "0,0", "1,1", "");
    expect(cad.snapshotStep(1)).toBe(SnapshotStatus.Changed);
    expect(cad.snapshotStep(1), "and it is over").toBe(SnapshotStatus.Changed);
  });

  test("ui state follows the command", () => {
    const cad = engine();
    expect(cad.uiState()).toMatchObject({
      prompt: "Command:",
      selectionCount: 0,
      spaceAccepts: true,
    });
    expect(cad.uiState().command).toBeUndefined();
    expect(cad.uiState().cursor).toBeUndefined();

    enter(cad, "L");
    cad.pointerMove(410, 280, 0);
    expect(cad.uiState()).toMatchObject({
      prompt: "Specify first point:",
      command: "LINE",
      cursor: [10, 20],
    });
  });

  test("Space stops submitting while a name is being typed", () => {
    const cad = engine();
    enter(cad, "LA");
    expect(cad.uiState().spaceAccepts).toBe(true);
    enter(cad, "N");
    expect(cad.uiState()).toMatchObject({
      prompt: "Enter name(s) for new layer(s):",
      spaceAccepts: false,
    });
    enter(cad, "Ground floor");
    expect(cad.uiState().spaceAccepts).toBe(true);
  });

  // ADR-0014: the geometry and the style table have revisions of their own.
  test("recolouring a layer changes the style table and not the geometry", () => {
    const cad = engine();
    enter(cad, "LA", "N", "walls", "S", "walls", "");
    enter(cad, "L", "0,0", "100,0", "");
    const styles = () => cad.readStyles(({ styles }) => [...styles]);
    // The style index is the low half of each word; the drawing order, the high half, is 0.
    const indices = () => cad.readScene((frame) => [...(frame.segmentStyles ?? [])]);
    expect(indices()).toEqual([0]);
    // Colour 7 is the theme's foreground; the weight is the ordinary one.
    const thin = [STYLE_WEIGHT_DEFAULT, 0, 0, 0];
    expect(styles()).toEqual([0, 0, 0, STYLE_FOREGROUND, ...thin]);

    const [geometry, table] = [cad.sceneRevision, cad.styleRevision];
    expect(enter(cad, "LA", "C", "1", "walls", "") & Dirty.Scene).toBeTruthy();
    expect(cad.sceneRevision).toBe(geometry);
    expect(cad.styleRevision).not.toBe(table);
    expect(styles()).toEqual([255, 0, 0, STYLE_RGB, ...thin]);
    expect(indices()).toEqual([0]);

    // A second line on layer 0 is a second style; drawing it changes both.
    enter(cad, "LA", "S", "0", "", "L", "0,10", "100,10", "");
    expect(cad.sceneRevision).not.toBe(geometry);
    expect(indices()).toEqual([0, 1]);
    expect(styles()).toEqual([255, 0, 0, STYLE_RGB, ...thin, 0, 0, 0, STYLE_FOREGROUND, ...thin]);

    // A lineweight is a byte of the row too: 0.50 mm is 50.
    enter(cad, "LA", "LW", "0.5", "walls", "");
    expect(styles().slice(0, 8)).toEqual([255, 0, 0, STYLE_RGB, 50, 0, 0, 0]);
  });

  test("log lines are fetched incrementally", () => {
    const cad = freshEngine();
    enter(cad, "L");
    const seen = cad.uiState().logTotal;
    enter(cad, "banana");
    expect(cad.logSince(seen)).toEqual(["Specify first point: banana", "A point is required."]);
    expect(cad.logSince(0)).toHaveLength(3);
  });

  test("escape cancels and the undo/redo keys walk the history", () => {
    const cad = engine();
    enter(cad, "L", "0,0", "10,0");
    expect(cad.key(KeyAction.Escape) & Dirty.Ui).toBeTruthy();
    expect(cad.uiState().prompt).toBe("Command:");

    expect(cad.key(KeyAction.Undo) & Dirty.Scene).toBeTruthy();
    expect(copyScene(cad).segments).toHaveLength(0);
    expect(cad.uiState()).toMatchObject({ canUndo: false, canRedo: true });

    expect(cad.key(KeyAction.Redo) & Dirty.Scene).toBeTruthy();
    expect(copyScene(cad).segments).toHaveLength(4);
  });

  test("history recall returns submitted lines", () => {
    const cad = engine();
    enter(cad, "L", "0,0");
    expect(cad.historyPrevious()).toBe("0,0");
    expect(cad.historyPrevious()).toBe("L");
    expect(cad.historyPrevious()).toBeUndefined();
    expect(cad.historyNext()).toBe("0,0");
    expect(cad.historyNext()).toBe("");
    expect(cad.historyNext()).toBeUndefined();
  });
});

describe("curves", () => {
  test("a circle crosses the boundary as one arc instance with a full sweep", () => {
    const cad = engine();
    enter(cad, "C", "100,50", "25");
    const scene = copyScene(cad);
    // Relative to the scene origin, which is the circle's centre here.
    expect(scene.arcs).toEqual([0, 0, 25, 0, Math.fround(2 * Math.PI)]);
    expect(scene.arcBatches).toEqual([StyleRole.Entity, 0, 1]);
    expect(scene.segments).toEqual([]);
  });

  test("a three-point arc is stored counter-clockwise", () => {
    const cad = engine();
    enter(cad, "A", "10,0", "0,10", "-10,0");
    const [, , radius, start, sweep] = copyScene(cad).arcs;
    expect(radius).toBeCloseTo(10, 5);
    expect(start).toBeCloseTo(0, 5);
    expect(sweep).toBeCloseTo(Math.PI, 5);
  });

  test("the circle preview is transient: overlay only, no scene change", () => {
    const cad = engine();
    enter(cad, "C", "0,0");
    const revision = cad.sceneRevision;
    cad.pointerMove(430, 260, 0); // world (30, 40): radius 50

    const overlay = copyOverlay(cad);
    expect(overlay.arcBatches).toEqual([StyleRole.Preview, 0, 1]);
    expect(overlay.arcs[2]).toBeCloseTo(50, 4);
    expect(cad.sceneRevision).toBe(revision);
    expect(copyScene(cad)).toEqual(EMPTY);
  });

  test("C is CIRCLE at the idle prompt and Close inside LINE", () => {
    const cad = engine();
    enter(cad, "L", "0,0", "10,0", "10,10", "C");
    expect(cad.uiState().prompt).toBe("Command:");
    expect(copyScene(cad).segments).toHaveLength(12);

    enter(cad, "C");
    expect(cad.uiState().command).toBe("CIRCLE");
  });
});

describe("overlay", () => {
  test("is empty until the pointer is over the canvas", () => {
    expect(copyOverlay(engine())).toEqual(EMPTY);
  });

  test("shows a crosshair, and a rubber band during LINE", () => {
    const cad = engine();
    cad.pointerMove(400, 300, 0);
    expect(copyOverlay(cad).batches).toEqual([StyleRole.Crosshair, 0, 6]);

    enter(cad, "L", "0,0");
    cad.pointerMove(450, 300, 0);
    const overlay = copyOverlay(cad);
    expect(overlay.batches).toEqual([StyleRole.Preview, 0, 1, StyleRole.Crosshair, 1, 6]);
    expect(overlay.segments.slice(0, 4)).toEqual([0, 0, 50, 0]);

    expect(cad.pointerLeave() & Dirty.Overlay).toBeTruthy();
    expect(copyOverlay(cad)).toEqual(EMPTY);
  });

  // DESIGN §26.3 criteria 5 and 6.
  test("pointer movement changes the overlay and never the scene revision", () => {
    const cad = engine();
    enter(cad, "L", "0,0", "100,0");
    const revision = cad.sceneRevision;
    for (let step = 0; step < 200; step += 1) {
      const dirty = cad.pointerMove(step, step, 0);
      expect(dirty & Dirty.Overlay).toBeTruthy();
      expect(dirty & Dirty.Scene).toBe(0);
    }
    expect(cad.sceneRevision).toBe(revision);
  });
});

describe("views into WASM memory", () => {
  // ADR-0002 §4: views die when memory grows, so the wrapper re-creates them on every pull.
  test("pulls stay correct after memory grows, while a retained view is detached", () => {
    const cad = engine();
    enter(cad, "L", "0,0", "100,0", "100,50", "");
    const before = copyScene(cad);
    const retained = cad.readScene((frame) => frame.segments);
    expect(retained.length).toBe(8);

    wasmMemory().grow(4);

    expect(retained.length).toBe(0); // the hazard the wrapper protects against
    expect(copyScene(cad)).toEqual(before);
  });

  test("both arrays of one pull are alive at the same time", () => {
    const cad = engine();
    enter(cad, "L", "0,0", "100,0", "");
    cad.pointerMove(10, 10, 0);
    const sizes = (frame: FrameBuffers) => [frame.segments.length, frame.batches.length];
    expect(cad.readScene(sizes)).toEqual([4, 3]);
    expect(cad.readOverlay(sizes)).toEqual([24, 3]); // the crosshair
  });
});

describe("object snap", () => {
  // The view is 800×600 at one pixel per unit, centred on the origin.
  const NEAR_THE_END = [498, 302] as const;

  function hoveringTheEnd(): CadEngine {
    const cad = engine();
    enter(cad, "L", "0,0", "100,0", "", "L");
    cad.pointerMove(...NEAR_THE_END, 0);
    return cad;
  }

  const markerBatches = (cad: CadEngine) =>
    cad.readOverlay((frame) => Array.from(frame.batches).filter((_, index) => index % 3 === 0));

  test("the UI state names the snap and reports the exact point", () => {
    const state = hoveringTheEnd().uiState();
    expect(state.snap).toBe("Endpoint");
    expect(state.cursor).toEqual([100, 0]);
  });

  test("the marker is in the overlay, in its own style, and the scene is untouched", () => {
    const cad = hoveringTheEnd();
    const revision = cad.sceneRevision;
    expect(markerBatches(cad)).toContain(StyleRole.SnapMarker);
    cad.pointerMove(300, 100, 0);
    expect(markerBatches(cad)).not.toContain(StyleRole.SnapMarker);
    expect(cad.uiState().snap).toBeUndefined();
    expect(cad.sceneRevision).toBe(revision);
  });

  test("F3 switches snapping off, and the overlay is flagged so the marker goes", () => {
    const cad = hoveringTheEnd();
    const dirty = cad.key(KeyAction.ToggleOsnap);
    expect(dirty & Dirty.Overlay).toBeTruthy();
    expect(cad.uiState().snap).toBeUndefined();
    expect(cad.uiState().cursor).toEqual([98, -2]);
  });

  test("a click commits the snap point", () => {
    const cad = hoveringTheEnd();
    cad.pointerDown(...NEAR_THE_END, 0, 0);
    cad.pointerUp(...NEAR_THE_END, 0, 0);
    enter(cad, "@0,50", "");
    expect(snapshotDxf(cad)).toContain(" 10\n100.0\n 20\n0.0\n");
  });
});

describe("drafting aids", () => {
  test("ORTHO constrains the pointer and reports a readout", () => {
    const cad = engine();
    cad.key(KeyAction.ToggleOrtho);
    enter(cad, "L", "0,0");
    cad.pointerMove(480, 280, 0); // world (80, 20)
    const state = cad.uiState();
    expect(state.cursor).toEqual([80, 0]);
    expect(state.tracking).toBe("Ortho: 80.0000 < 0°");
  });

  test("POLAR draws its tracking line in the overlay only while locked", () => {
    const cad = engine();
    cad.key(KeyAction.TogglePolar);
    enter(cad, "L", "0,0");
    const styles = () =>
      cad.readOverlay((frame) => Array.from(frame.batches).filter((_, index) => index % 3 === 0));

    cad.pointerMove(480, 296, 0); // four pixels off the horizontal
    expect(styles()).toContain(StyleRole.Tracking);
    expect(cad.uiState().tracking).toBe("Polar: 80.0000 < 0°");

    cad.pointerMove(480, 260, 0);
    expect(styles()).not.toContain(StyleRole.Tracking);
    expect(cad.uiState().tracking).toBeUndefined();
  });
});

describe("grid", () => {
  const roles = (cad: CadEngine) =>
    cad.readOverlay((frame) => Array.from(frame.batches).filter((_, index) => index % 3 === 0));

  test("is on from the start, in the overlay, as minor then major lines", () => {
    const cad = freshEngine();
    expect(roles(cad)).toEqual([StyleRole.GridMinor, StyleRole.GridMajor]);
    expect(cad.readScene((frame) => frame.segments.length)).toBe(0);
  });

  test("F7 hides and shows it without touching the scene", () => {
    const cad = freshEngine();
    enter(cad, "L", "0,0", "100,0", "");
    const revision = cad.sceneRevision;

    expect(cad.key(KeyAction.ToggleGrid) & Dirty.Overlay).toBeTruthy();
    expect(roles(cad)).toEqual([]);
    cad.key(KeyAction.ToggleGrid);
    expect(roles(cad)).toContain(StyleRole.GridMajor);
    expect(cad.sceneRevision).toBe(revision);
  });

  test("zooming out shows fewer, wider-spaced lines instead of a solid fill", () => {
    const cad = freshEngine();
    const lines = () => cad.readOverlay((frame) => frame.segments.length / 4);
    const before = lines();
    for (let step = 0; step < 12; step += 1) cad.wheel(400, 300, 400, 0);
    expect(lines()).toBeLessThan(before * 2);
    expect(lines()).toBeGreaterThan(20);
  });
});

describe("grips", () => {
  const roles = (cad: CadEngine) =>
    cad.readOverlay((frame) => Array.from(frame.batches).filter((_, index) => index % 3 === 0));

  /** A line from the origin to (100, 0), selected by a click away from its grips. */
  function selectedLine(): CadEngine {
    const cad = engine();
    enter(cad, "L", "0,0", "100,0", "");
    cad.pointerDown(430, 300, 0, 0);
    cad.pointerUp(430, 300, 0, 0);
    return cad;
  }

  test("a selected entity shows grips in the overlay; the scene is untouched", () => {
    const cad = selectedLine();
    expect(roles(cad)).toEqual([StyleRole.Selection, StyleRole.Grip, StyleRole.Crosshair]);
    expect(cad.key(KeyAction.Escape) & Dirty.Scene).toBe(0);
    expect(roles(cad)).not.toContain(StyleRole.Grip);
  });

  test("the grip under the pointer is hot, and clicking it starts a stretch", () => {
    const cad = selectedLine();
    cad.pointerMove(498, 302, 0);
    expect(roles(cad)).toContain(StyleRole.GripHot);

    cad.pointerDown(498, 302, 0, 0);
    cad.pointerUp(498, 302, 0, 0);
    expect(cad.uiState().command).toBe("STRETCH");
    expect(cad.uiState().prompt).toBe("Specify stretch point:");
  });

  test("dropping the grip edits the entity in one undoable step", () => {
    const cad = selectedLine();
    cad.pointerDown(500, 300, 0, 0);
    cad.pointerUp(500, 300, 0, 0);
    const revision = cad.sceneRevision;
    cad.pointerMove(560, 240, 0);
    expect(cad.sceneRevision).toBe(revision);

    expect(enter(cad, "150,50") & Dirty.Scene).toBeTruthy();
    // R2000: the end point's Z sits between the start and end groups (ADR-0018).
    expect(snapshotDxf(cad)).toContain(" 10\n0.0\n 20\n0.0\n 30\n0.0\n 11\n150.0\n 21\n50.0\n");
    expect(cad.uiState().selectionCount).toBe(1);

    cad.key(KeyAction.Undo);
    expect(snapshotDxf(cad)).toContain(" 11\n100.0\n 21\n0.0\n");
    expect(cad.uiState().selectionCount).toBe(1);
  });
});

// #193: a layout's scene carries the model's regions and the paper's, and
// the viewports buffer is laid out per region of it.
describe("paper space", () => {
  test("a layout's regions, viewports, and transforms agree in shape", () => {
    const cad = engine();
    enter(cad, "REC", "0,0", "100,100");
    enter(cad, "LAYOUT", "N", "Sheet");
    enter(cad, "MVIEW", "20,20", "220,220", "MVIEW", "250,20", "350,120");
    enter(cad, "L", "20,250", "350,250", "");
    const regions = cad.readScene((frame) => Array.from(frame.regions ?? []));
    const regionCount = regions.length / WORDS_PER_REGION;
    expect(regionCount).toBe(2);
    expect(regions[REGION_PAPER_WORD]).toBe(0);
    expect(regions[WORDS_PER_REGION + REGION_PAPER_WORD]).toBe(1);
    // The model's one polyline: four segments; the paper's: two frames and a line.
    expect(regions.slice(0, 2)).toEqual([0, 4]);
    expect(regions.slice(WORDS_PER_REGION, WORDS_PER_REGION + 2)).toEqual([4, 9]);
    expect(cad.sceneTransform()).toHaveLength(4 * regionCount);
    const viewports = cad.sceneViewports();
    expect(viewports).toHaveLength(1 + 2 * (4 + 4 * regionCount));
    const plan = scenePlan(viewports, regionCount);
    expect(plan.onPaper).toBe(true);
    expect(plan.viewports).toHaveLength(2);
    // The first viewport's frame, in clip space, is inside the canvas.
    const [x0, y0, x1, y1] = plan.viewports[0]?.frame ?? [];
    for (const value of [x0, y0, x1, y1]) {
      expect(Math.abs(value ?? 2)).toBeLessThanOrEqual(1);
    }
    expect(x0).toBeLessThan(x1 ?? 0);
    expect(y0).toBeLessThan(y1 ?? 0);
    expect(plan.viewports[0]?.transforms).toHaveLength(4 * regionCount);
    enter(cad, "MODEL");
    expect(cad.sceneViewports()).toHaveLength(0);
    expect(scenePlan(cad.sceneViewports(), 1)).toEqual({ onPaper: false, viewports: [] });
    expect(cad.readScene((frame) => (frame.regions ?? []).length / WORDS_PER_REGION)).toBe(1);
  });

  // #401: a layout with no viewport on is still paper: the model is drawn
  // through no viewport, and the paper's own objects are drawn.
  test("a layout with no viewport is paper, with nothing of the model on it", () => {
    const cad = engine();
    enter(cad, "L", "0,0", "100,0", "");
    enter(cad, "LAYOUT", "N", "Sheet");
    enter(cad, "L", "20,250", "350,250", "");
    const regions = cad.readScene((frame) => Array.from(frame.regions ?? []));
    const regionCount = regions.length / WORDS_PER_REGION;
    expect(scenePlan(cad.sceneViewports(), regionCount)).toEqual({ onPaper: true, viewports: [] });
    // The paper's line is in a region flagged paper, which is what is drawn.
    expect(regions[WORDS_PER_REGION * (regionCount - 1) + REGION_PAPER_WORD]).toBe(1);
    // A viewport made and erased: paper again, with none.
    enter(cad, "MVIEW", "20,20", "220,220");
    expect(scenePlan(cad.sceneViewports(), regionCount).viewports).toHaveLength(1);
    enter(cad, "U");
    expect(scenePlan(cad.sceneViewports(), regionCount)).toEqual({ onPaper: true, viewports: [] });
  });
});

// #254: a proposal through the engine: shown, the drawing untouched, then
// accepted as one undo.
describe("proposals", () => {
  // #529: the overlay brings the picture of a proposal's underlay, which no
  // scene has yet; Accept puts it in the scene, and one undo takes all of it.
  test("an underlay's picture is the overlay's until Accept, then the scene's", async () => {
    const cad = engine();
    const bytes = await encodePng(new Uint8ClampedArray(8 * 4 * 4).fill(90), 8, 4);
    const overlay = () =>
      cad.readOverlay((frame) => ({
        images: frame.images?.length ?? 0,
        source: Array.from(frame.imageSources ?? []),
        bytes: frame.imageSources ? frame.imageBytes?.(frame.imageSources[0] ?? 0) : undefined,
      }));
    expect(overlay()).toEqual({ images: 0, source: [], bytes: undefined });
    cad.propose(
      JSON.stringify({
        version: 27,
        operations: [
          { op: "circle", center: [40, 20], radius: 5 },
          {
            op: "underlay",
            marks: [
              { pixel: [0, 4], point: [0, 0] },
              { pixel: [8, 4], point: [80, 0] },
            ],
          },
        ],
      }),
      { name: "plan.png", bytes },
    );
    expect(cad.proposalSummary()).toMatchObject({ added: 2, underlay: true });
    const shown = overlay();
    expect(shown.images).toBe(6);
    expect(shown.source.slice(3, 5)).toEqual([8, 4]);
    expect(shown.bytes).toEqual(bytes);
    expect(cad.readScene((frame) => frame.images?.length)).toBe(0);

    cad.acceptProposal();
    expect(overlay().images).toBe(0);
    expect(cad.readScene((frame) => frame.images?.length)).toBe(6);
    enter(cad, "U");
    expect(cad.readScene((frame) => [frame.images?.length, frame.arcs.length])).toEqual([0, 0]);
  });

  test("propose, summarise, accept, and undo as one step", () => {
    const engine = new CadEngine();
    engine.resize(800, 600);
    const before = engine.uiState().revision;
    engine.propose(
      JSON.stringify({
        version: 1,
        operations: [
          { op: "circle", center: [0, 0], radius: 5 },
          {
            op: "line",
            points: [
              [0, 0],
              [10, 0],
            ],
          },
        ],
      }),
    );
    expect(engine.uiState().revision).toBe(before);
    expect(engine.proposalSummary()).toMatchObject({ headline: "Adds 2 objects", added: 2 });
    const accepted = engine.acceptProposal();
    expect(accepted.refused).toBeUndefined();
    expect(accepted.dirty & Dirty.Scene).not.toBe(0);
    expect(engine.acceptProposal()).toEqual({
      dirty: 0,
      refused: "There is no proposal to accept.",
    });
    expect(engine.proposalSummary()).toBeUndefined();
    expect(engine.uiState().canUndo).toBe(true);
    engine.submitText("U");
    expect(engine.uiState().canUndo).toBe(false);
    engine.propose("{}");
    expect(engine.proposalSummary()?.error).toMatch(/^the proposal is not valid: /);
    expect(engine.logSince(0).at(-1)).toMatch(/^The proposal is not valid:/);
    engine.rejectProposal();
    engine.dispose();
  });
});
