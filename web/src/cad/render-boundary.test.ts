// The TypeScript half of the render-boundary suite (DESIGN §41). The Rust
// half is crates/cad-render/tests/render_boundary.rs.
import { readFile } from "node:fs/promises";
import { beforeAll, describe, expect, test } from "vitest";
import { renderFrame, type FrameSink } from "../renderer/render-frame";
import { CadEngine } from "./engine";
import { loadEngineForTests } from "./test-support";

beforeAll(loadEngineForTests);

/** Public members of the exported `CadSession` class, from the generated typings. */
async function exportedSessionApi(): Promise<string[]> {
  const typings = await readFile(new URL("./pkg/cad_wasm.d.ts", import.meta.url), "utf8");
  const body = /export class CadSession \{([\s\S]*?)\n\}/.exec(typings)?.[1];
  if (!body) throw new Error("CadSession is missing from the generated typings");
  return [...body.matchAll(/^ {4}(?:readonly )?(\w+)(?=[(:])/gm)]
    .map((match) => match[1] ?? "")
    .filter((name) => !["free", "constructor"].includes(name) && !name.startsWith("__"))
    .sort();
}

describe("WASM API surface", () => {
  // ADR-0002 §7 forbids per-entity and per-vertex accessors. Every export is
  // listed here on purpose: adding one fails this test, so the addition gets
  // reviewed for coarseness before it ships.
  test("is exactly the reviewed set of coarse calls", async () => {
    expect(await exportedSessionApi()).toEqual([
      // #254: a proposal accepted as one undo, in one call.
      "accept_proposal",
      // #260: what a request to the AI may carry, whole, shown before the user consents to send it.
      "ai_context",
      // #525: a picture the host made, its bytes whole, handed to the command waiting for it.
      "attach_picture",
      "dismiss_import_report",
      // A double click, one event: on a text, the engine edits it.
      "double_click",
      // #319: what a format will not include, the list whole, before the save.
      "export_losses",
      "history_next",
      "history_previous",
      // ADR-0042: a picture's bytes, once per picture, to decode into a texture; and the list of
      // the drawing's pictures by fingerprint, read with the scene.
      "image_bytes",
      "image_sources",
      // #222, #585: a file INSERT asked for, DWG or DXF, read whole and handed over in one call.
      "insert_drawing",
      "invoke",
      "key",
      // #318: a drawing file read whole, DWG or DXF by its bytes, in one call.
      "load_drawing",
      "log_since",
      "mark_exported",
      // #245: File › New, the whole drawing replaced in one call.
      "new_drawing",
      // #410: a line for the log from the host, once per file the browser refused to write.
      "notify",
      "overlay_arc_batches",
      "overlay_arcs",
      "overlay_batches",
      // ADR-0042: a picture being placed or proposed, its batches and words, one buffer each.
      "overlay_image_batches",
      "overlay_image_words",
      "overlay_images",
      "overlay_segments",
      "overlay_transform",
      // ADR-0021: the fill of a hatch being previewed or highlighted, as triangles, one buffer each.
      "overlay_triangle_batches",
      "overlay_triangles",
      // #187: model space as a PDF, one call, the file whole.
      "plot_pdf",
      "pointer_down",
      "pointer_leave",
      "pointer_move",
      // #220: the pointer rested a moment, which only the host can time.
      "pointer_rest",
      "pointer_up",
      // #254: the proposal as the panel shows it, whole, in one call.
      "proposal_summary",
      // #254: an intent document run against a copy and kept as the proposal, in one
      // call, with the picture its request went with (#529).
      "propose",
      // #575: the drawing the browser kept read whole, with its file's format, in one call.
      "recover_drawing",
      // #254: the proposal dropped, in one call.
      "reject_proposal",
      "resize",
      // #186: what the browser kept between sessions, given back in one call.
      "restore_settings",
      "scene_arc_batches",
      // ADR-0015: the path distance and direction of every arc instance, as one buffer.
      "scene_arc_distances",
      // ADR-0014: one style index per arc instance, as one buffer.
      "scene_arc_styles",
      "scene_arcs",
      "scene_batches",
      // ADR-0022: which instances changed since the last frame, as one buffer of ranges.
      "scene_dirty_ranges",
      // ADR-0042: the committed pictures, their definition and fade, and one style word each.
      "scene_image_styles",
      "scene_image_words",
      "scene_images",
      // ADR-0015: the linetype patterns the style table names, as one buffer.
      "scene_patterns",
      // #188: the runs of instances drawn under each region's transform, with the scene.
      "scene_regions",
      "scene_revision",
      // ADR-0015: the path distance of every segment instance, as one buffer.
      "scene_segment_distances",
      // ADR-0014: one style index per segment instance, as one buffer.
      "scene_segment_styles",
      "scene_segments",
      // ADR-0014: the revision of the style table, and the table as one buffer.
      "scene_style_revision",
      "scene_styles",
      "scene_transform",
      // ADR-0021: the committed fills as triangles, their batches, and one style index per triangle.
      "scene_triangle_batches",
      "scene_triangle_styles",
      "scene_triangles",
      // #193: the viewports of the layout shown, with the model's transforms through each, every frame.
      "scene_viewports",
      // ADR-0024: the autosave's snapshot in slices — begun, stepped by a budget of records, taken as one buffer.
      "snapshot_begin",
      "snapshot_bytes",
      // #319: the drawing as a file of a format, whole, in one call (was snapshot_dxf).
      "snapshot_file",
      "snapshot_step",
      "submit_text",
      // #222: the file WBLOCK made, name and text in one call.
      "take_block_file",
      "take_host_request",
      "ui_state",
      "wheel",
    ]);
  });

  test("the free functions are the module's version, the hatch swatches, and the panic path", async () => {
    const typings = await readFile(new URL("./pkg/cad_wasm.d.ts", import.meta.url), "utf8");
    const exported = [...typings.matchAll(/^export function (\w+)\(/gm)]
      .map((match) => match[1] ?? "")
      .filter((name) => !name.startsWith("__"))
      .sort();
    expect(exported).toEqual([
      "core_version",
      // #346: the program's hatch patterns with their swatches, static data
      // read once when the hatch dialog opens; nothing of a drawing.
      "hatch_swatches",
      // wasm-bindgen's own: the module's synchronous loader.
      "initSync",
      // #176: the one call that makes the engine fail on purpose, reached only
      // from the debug handle, so the recovery path is exercised end to end.
      "panic_for_test",
      // #176: the panic's message, read once after it, from a static and
      // nothing of the session.
      "panic_message",
      // wasm-bindgen's own: runs when the module is instantiated.
      "start",
    ]);
  });

  test("nothing in it names an entity, a vertex, or an index", async () => {
    for (const name of await exportedSessionApi()) {
      expect(name).not.toMatch(/entity|entities|vertex|vertices|get_|_at$|_count$/);
    }
  });
});

describe("calls across the boundary per frame", () => {
  type Revisions = { sceneRevision: number | undefined; styleRevision: number | undefined };
  const sink = (): FrameSink & Revisions => ({
    sceneRevision: undefined,
    styleRevision: undefined,
    updateScene(revision) {
      this.sceneRevision = revision;
    },
    updateStyles(revision) {
      this.styleRevision = revision;
    },
    updateOverlay() {},
    draw() {},
  });

  /** Counts every engine method `renderFrame` calls. */
  function counting(engine: CadEngine): { source: CadEngine; calls: () => number } {
    let calls = 0;
    const source = new Proxy(engine, {
      get(target, property) {
        const value = Reflect.get(target, property, target) as unknown;
        if (typeof value !== "function") {
          calls += 1; // a getter such as sceneRevision
          return value;
        }
        return (...args: unknown[]) => {
          calls += 1;
          return (value as (...args: unknown[]) => unknown).apply(target, args);
        };
      },
    });
    return { source, calls: () => calls };
  }

  function engineWithLines(count: number): CadEngine {
    const engine = new CadEngine();
    engine.resize(800, 600);
    engine.submitText("L");
    for (let index = 0; index <= count; index += 1) engine.submitText(`${index * 2},${index % 9}`);
    engine.submitText("");
    return engine;
  }

  test("do not grow with the number of entities", () => {
    const perFrame = [1, 100, 2000].map((lines) => {
      const { source, calls } = counting(engineWithLines(lines));
      const target = sink();
      renderFrame(source, target); // first frame: includes the one-off scene upload
      const afterFirst = calls();
      source.pointerMove(100, 100, 0);
      renderFrame(source, target); // steady state
      return { first: afterFirst, steady: calls() - afterFirst - 1 };
    });

    expect(perFrame[1]).toEqual(perFrame[0]);
    expect(perFrame[2]).toEqual(perFrame[0]);
    // Two revision checks — geometry and style table — the overlay read,
    // and two transforms.
    // Two revision checks, the overlay, the scene's transforms, the viewports (#193), the overlay's transform.
    expect(perFrame[0]?.steady).toBe(6);
  });
});
