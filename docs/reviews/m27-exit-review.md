# M27 exit review — Drawings from Images

**Date:** 2026-12-23  
**Scope:** an image in the drawing as an underlay, and an image with an AI request: a photo of a sketch, a scan, or a PDF page made into an editable drawing ([roadmap](../roadmap.md), milestone M27, epic #366, [ADR-0042](../adr/0042-drawings-from-images.md)).  
**Outcome:** Every item is implemented and tested, and the nightly asked L7 live for the first time and passed it, 22 of 22. The exit found and fixed one fault: Chromium stored a greyscale scan as colour, at twice the size. Four limits stand:
- a sheet's small figures are where the model slips: the scans are right 9 to 11 times of 12, the sketches every time;
- a plan of many steps is traced rather than drawn to its sizes, its overall size up to 1.4% out;
- no photograph of a real hand sketch has been tried, only sketches generated to look like one;
- DWG does not carry images.

What M27 delivered:
- **Images in the drawing** (#524): a definition table, an image entity whose geometry is its frame, and a fourth committed instance kind. A picture's bytes cross to the page once; pan and zoom upload nothing.
- **The commands** (#525): `IMAGEATTACH`, `IMAGE`, `IMAGEADJUST`, `IMAGEFRAME`. The browser makes every picture, at most 2,048 pixels on its long side by default, and drops what a photo's file holds beyond its pixels, such as where it was taken.
- **DXF** (#526): the standard `IMAGE` and `IMAGEDEF`, with a copy of the picture, so a drawing is whole in one file. A picture another program names by path is shown as its frame until Reload finds it.
- **Paper** (#527): `PLOT` embeds each picture once, as it is held.
- **PDF pages** (#528): drawn by pdf.js, fetched the first time a PDF is chosen.
- **The AI** (#529): an image goes with one request, after a consent that shows it, and is never stored by the service. The answer lays it under what it draws (`underlay`, intent version 27).
- **L7** (#530): 22 cases judged on sizes, structure, dimensions, and placement.

## The scenario

`web/e2e/m27-scenario.spec.ts` runs in Chromium and Firefox. Its images are L7's; the request is answered by the tests' stand-in service from the corpus's recording of the real model.
1. **A scan traced**: the telephone exchange's survey sheet is attached one unit a pixel, set to its written 28′-11⅛″ with `ALIGN` by two corners picked on it, and traced over by picking the plan's six corners. Each corner lands within two of the scan's pixels, 43 mm, of the sizes the sheet writes.
2. **A sketch sent**: the photo of an L-shaped room goes with a request once the user agrees, and reaches the service as the picture it is. The answer is previewed over the photo with nothing yet in the drawing, and accepted: the outline exactly to the written sizes, the photo under it within 5% of its width. `U` takes both away and `REDO` brings them back.
3. **Saved, opened, plotted**: the DXF, holding a PNG and a JPEG, is opened in another browser session, where both pictures are drawn, and is written again byte for byte. The plot embeds each once.

## Done when (M27)

| Criterion | Met by | Evidence |
| --- | --- | --- |
| An image attached, placed, transformed, saved in DXF and opened again, and plotted, by command | #524–#527 | Headless tests per command; `images.spec.ts`; the scenario |
| A sketch, a scan, or a PDF page sent with a request drawn to the sizes it writes, previewed over the image, one undo; a question where none is written | #528–#530 | The scenario; L7, two of its sketches with no size; the PDF pages below |
| L7 at its target in English and Portuguese, in the nightly | #530 | [Run 51288207637](https://github.com/cadslate2d/cadslate2d-ai-service/actions/runs/51288207637): 11/11 and 11/11, the whole corpus 250/250 |
| The scenario and the review | #531 | `web/e2e/m27-scenario.spec.ts`; this review |

## Measurements

**The nightly, live.** L7 passed 20 of 22 at the first ask and the other two at the second: once the image was laid twice (`bracket-pt`), once the telephone exchange's step was misplaced (`telephone-en`). A median answer took 9 s, the longest 35 s.

**PDF pages.** The spike's two pages, L5's bracket and pump sheets, were plotted by the app, attached as PDFs, and asked on staging four times each, now that the image is sent at its own size:

| Page | Written sizes drawn | Underlay |
| --- | --- | --- |
| Bracket, front view (80, 60) | 4 of 4 answers | within 2 pixels of 2,048 |
| Pump, front elevation (600, 250, 420) | 3 of 4 answers; one left out the nozzle that reaches 420, and said so | within 2 pixels of 2,048 |

In the spike the bracket's underlay was 5% of the image's width out. They are not in L7: they are two pages, judged by hand.

**The library.** The spike's fourth scan, the Free Library of Philadelphia's first floor (HABS PA-6754), asked four times the same day: an outline of many steps, with 64′-0½″ and 100′-2¾″ written overall. Every answer traced it, saying that the steps not dimensioned were read from the scan. The overall sizes came out 0.7% and 0.9% small, right to 0.2%, 0.9% and 0.8% large, and 1.4% and 0.1% large: none exactly both. The replies do not say that the overall size was missed.

**The fault found.** The scan is greyscale with a grey colour profile. Chromium's conversion leaves 0.3% of its pixels with one colour a level off, so the host's "every pixel is grey" failed and the scan was kept as colour. A pixel one level apart is now grey:

| Scan | Kept as colour | Kept as grey |
| --- | --- | --- |
| Telephone exchange | 413 kB | 192 kB |
| Leopold shack | 508 kB | 267 kB |

The picture goes in the DXF, the autosave, the plot, and the request, so each was as much larger. Firefox was right already.

## The whole suite

`make check` passes. The browser suite, in Chromium and Firefox on the development machine: 650 passed, 36 skipped by design. Four tests failed in the full run: the M12, M14, and M21 scenarios in Chromium, at the 30 s limit, and the panic test in Firefox, whose autosave had not been kept within the test's pause. Each passed 3 of 3 in both browsers when run apart. Those scenarios take 20–25 s of their 30 with eight at once, so a busy machine pushes them over.

## Registry sweep

New commands, each registered, in `docs/commands.md`, and on a menu:

| Command | Menu | Intent operation |
| --- | --- | --- |
| `IMAGEATTACH` (`IAT`) | Insert › Raster Image Reference... | `underlay`, fed the request's picture, never a file |
| `IMAGE` (`IM`) | Modify › Object › Image › Image List | — |
| `IMAGEADJUST` (`IAD`) | Modify › Object › Image › Adjust... | `underlay`'s `fade` |
| `IMAGEFRAME` | Modify › Object › Image › Frame On, Frame Off | — |

`PURGE` gained `Images`. The intent is at version 27.

## What it does not do, and why

- **DWG carries no images.** A drawing with images is written without them, and the save says so first (ADR-0042 §4).
- **A picture is not clipped, and has no brightness or contrast** (ADR-0042 §6).
- **A PDF's lines are not made into objects**: a page is a picture. Importing its geometry is another feature, by its own ADR.
- **A size a sheet gives only by subtraction** is worked out right about half the time (`test-data/ai/README.md`). The request can name it.
- **A plan of many steps is not held to its written overall size.** The library above. Nothing checks it: the requirements check acts on sheets alone (M26), and the engine does not read the image. A drafter should measure such an outline against the sheet before using it.
- **A photo's perspective is not corrected.** The underlay is moved, turned, and scaled, so a photo taken askew agrees at its two marks and drifts between them. The drawing follows the written sizes either way.

## For the maintainer

- Photograph a sketch of your own, send it from the panel, and see whether the sizes come back. It is the one input the milestone is named for that no test has. A few such photographs would make L7 cases.
- What comes after M27 is yours to choose; no milestone of new features is planned.
