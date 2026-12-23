// The flange's DXF, written by the program's own engine: the page has no
// DXF writer. Loaded when a file is first asked for, for its size.
import { CadEngine, loadEngine } from "../cad/engine";
import { downloadFiles } from "../app/host-services";
import { commands, fileName, type Flange } from "./flange";

/** The flange as DXF. The engine must be loaded. */
export function flangeDxf(flange: Flange): Uint8Array<ArrayBuffer> {
  const engine = new CadEngine();
  try {
    for (const [command, ...answers] of commands(flange)) {
      engine.invoke(command);
      for (const answer of answers) engine.submitText(answer);
    }
    return engine.snapshotFile("dxf");
  } finally {
    engine.dispose();
  }
}

export async function downloadFlange(flange: Flange): Promise<void> {
  await loadEngine();
  await downloadFiles.saveAs(fileName(flange), flangeDxf(flange), "application/dxf");
}
