// The question for a click to save with (#574): a browser shows its file
// picker, or asks whether a file may be written, only right after a key press
// or a click. A save that had to wait for another has outlived its own.
import { useEffect, useSyncExternalStore } from "react";
import type { CadApp } from "../app/cad-app";

export function SaveAgain({ app }: { app: CadApp }) {
  const { saveAgain } = useSyncExternalStore(app.ui.subscribe, app.ui.getSnapshot);
  useEffect(() => {
    if (!saveAgain) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        app.cancelSaveAgain();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [app, saveAgain]);
  if (!saveAgain) return null;
  return (
    <div className="warning" role="dialog" aria-label="Save again" data-testid="save-again">
      <p className="warning__title">The drawing is not saved yet.</p>
      <p className="warning__lines">The browser needs a click before it can go on with the save.</p>
      <div className="warning__actions">
        <button type="button" className="text-editor__button" onClick={() => app.cancelSaveAgain()}>
          Cancel
        </button>
        <button
          type="button"
          className="text-editor__button text-editor__button--primary"
          autoFocus
          onClick={() => app.saveAgain()}
        >
          Save
        </button>
      </div>
    </div>
  );
}
