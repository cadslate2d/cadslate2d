// The flange's DXF, written by the program's own engine: the page has no
// DXF writer. Loaded when a file is first asked for, for its size.
import { CadEngine, loadEngine } from "../cad/engine";
import { downloadFiles } from "../app/host-services";
import { commands, fileName, type Flange } from "./flange";

/** The flange as DXF, whole or not at all. The engine must be loaded. */
export function flangeDxf(flange: Flange): Uint8Array<ArrayBuffer> {
  const engine = new CadEngine();
  try {
    for (const [command, ...answers] of commands(flange)) {
      engine.invoke(command);
      for (const answer of answers) engine.submitText(answer);
      // An answer refused leaves its command asking: the cut would be missing.
      if (engine.uiState().command !== undefined)
        throw new Error(`${command} refused ${answers.join(" ")}`);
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
