import { useEffect, useRef, useState } from "react";
import type { CadApp } from "../app/cad-app";
import { CanvasController } from "../app/canvas-controller";
import { webGl2Available } from "../renderer/webgl/support";

/** The model-space canvas. React holds no drawing data; it only hosts the element. */
export function CanvasView({ app }: { app: CadApp }) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [supported] = useState(webGl2Available);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const controller = new CanvasController(canvas, app);
    return () => controller.dispose();
  }, [app]);

  return (
    <section className="canvas-region" aria-label="Model space">
      {supported ? (
        <canvas ref={canvasRef} className="canvas-region__canvas" />
      ) : (
        <div className="canvas-region__message">
          <div>
            <p className="canvas-region__error" role="alert">
              WebGL2 is not available in this browser, so the drawing area cannot be shown.
            </p>
            <p>
              Read about what CadSlate2D does: <a href="features/">its features</a>,{" "}
              <a href="tutorial/">the tutorial</a>, <a href="dwg-editor/">DWG and DXF files</a>,{" "}
              <a href="commands/">every command</a>, and{" "}
              <a href="ai-assistant/">the AI assistant</a>.
            </p>
          </div>
        </div>
      )}
    </section>
  );
}
