// Saving to a file where the browser allows it (DESIGN §25.3; #159). The
// File System Access pickers cannot be driven headless, so the harness fakes
// them in Chromium: files live in the page, and the test reads them back.
// Firefox has no such API; its saves are downloads (`files.spec.ts`).
import { expect, test } from "@playwright/test";
import { autosaved, enter, fakeFiles, lines, logLines, openApp, prompt } from "./support";

test.describe("file handles", () => {
  test("SAVE asks once, then writes back to the same file; SAVEAS asks again", async ({
    page,
    browserName,
  }) => {
    test.skip(browserName !== "chromium", "the File System Access API is Chromium's");
    await openApp(page, { fileSystemAccess: "fake" });
    let downloads = 0;
    page.on("download", () => (downloads += 1));

    await enter(page, "L", "0,0", "100,50", "");
    await expect(page.getByTestId("document")).toHaveText("Untitled •");
    await expect(page).toHaveTitle("• CadSlate2D");

    // The first save has no file yet: the picker is shown once.
    await page.keyboard.press("Control+s");
    await expect(logLines(page).last()).toHaveText("Drawing exported as DXF.");
    let store = await fakeFiles(page);
    expect(store.pickers).toEqual({ save: 1, open: 0 });
    expect(lines(store.files["drawing.dxf"] ?? "")).toEqual([[0, 0, 100, 50]]);
    await expect(page.getByTestId("document")).toHaveText("drawing.dxf");
    await expect(page).toHaveTitle("drawing.dxf — CadSlate2D");

    // A change, and SAVE again: written back, no dialog.
    await enter(page, "C", "50,50", "10");
    await expect(page.getByTestId("document")).toHaveText("drawing.dxf •");
    await enter(page, "SAVE");
    await expect(prompt(page)).toHaveText("Command:");
    store = await fakeFiles(page);
    expect(store.pickers.save).toBe(1);
    expect(store.files["drawing.dxf"]).toContain("AcDbCircle");
    await expect(page.getByTestId("document")).toHaveText("drawing.dxf");

    // SAVEAS asks the format, Enter keeping it, then where, even with a file.
    await enter(page, "SAVEAS");
    await expect(prompt(page)).toHaveText("Save as or [DXF/DWG2000/DWG2004/DWG2007] <DXF>:");
    await enter(page, "");
    await expect(prompt(page)).toHaveText("Command:");
    store = await fakeFiles(page);
    expect(store.pickers.save).toBe(2);
    expect(downloads).toBe(0);

    // #319: saved as DWG, the drawing is of that format: SAVE writes the
    // DWG back to the file the dialog chose, no dialog.
    await enter(page, "SAVEAS", "DWG2004");
    await expect(prompt(page)).toHaveText("Command:");
    await expect(page.getByTestId("document")).toHaveText("drawing.dwg");
    store = await fakeFiles(page);
    expect(store.pickers.save).toBe(3);
    expect(store.files["drawing.dwg"]).toBe("AC1018");
    await enter(page, "L", "0,0", "1,1", "", "SAVE");
    await expect(prompt(page)).toHaveText("Command:");
    store = await fakeFiles(page);
    expect(store.pickers.save).toBe(3);
    await expect(page.getByTestId("document")).toHaveText("drawing.dwg");
  });

  // Chromium shows a picker only right after a key press or a click (#574).
  test("a save the browser wants a click for is offered as one", async ({ page, browserName }) => {
    test.skip(browserName !== "chromium", "the File System Access API is Chromium's");
    await openApp(page, { fileSystemAccess: "fake" });
    await page.evaluate(() => {
      const scope = window as unknown as { showSaveFilePicker: (options?: object) => unknown };
      const picker = scope.showSaveFilePicker;
      let refusals = 2;
      scope.showSaveFilePicker = (options) =>
        refusals-- > 0
          ? Promise.reject(new DOMException("Must be handling a user gesture.", "SecurityError"))
          : picker(options);
    });
    const question = page.getByTestId("save-again");
    await enter(page, "L", "0,0", "100,50", "");
    await page.keyboard.press("Control+s");
    await expect(question).toContainText("The drawing is not saved yet.");
    await page.keyboard.press("Escape");
    await expect(question).toHaveCount(0);
    await expect(page.getByTestId("document")).toHaveText("Untitled •");

    await page.keyboard.press("Control+s");
    await question.getByRole("button", { name: "Save", exact: true }).click();
    await expect(question).toHaveCount(0);
    await expect(page.getByTestId("document")).toHaveText("drawing.dxf");
    const store = await fakeFiles(page);
    expect(lines(store.files["drawing.dxf"] ?? "")).toEqual([[0, 0, 100, 50]]);
  });

  // A real handle rides in the autosave record (it survives the structured
  // clone); the faked ones here are plain objects and cannot, so this checks
  // the name, and that the drawing comes back under it.
  test("a recovered drawing remembers its file's name", async ({ page, browserName }) => {
    test.skip(browserName !== "chromium", "the File System Access API is Chromium's");
    await openApp(page, { fileSystemAccess: "fake" });
    await enter(page, "L", "0,0", "100,50", "");
    await page.keyboard.press("Control+s");
    await expect(page.getByTestId("document")).toHaveText("drawing.dxf");
    await enter(page, "C", "50,50", "10");
    await autosaved(page, "AcDbCircle");
    page.once("dialog", (dialog) => void dialog.accept());
    await page.reload();
    await openApp(page, { fileSystemAccess: "fake" });
    const offer = page.getByTestId("recovery");
    await expect(offer).toContainText("drawing.dxf, kept at");
    await offer.getByRole("button", { name: "Recover" }).click();
    // Its changes since are in no file (#575).
    await expect(page.getByTestId("document")).toHaveText("drawing.dxf •");
  });
});
