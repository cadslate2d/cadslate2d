# ADR-0044: A layout's paper lies where every program puts it

**Status:** Accepted (2026-12-25)  
**Date:** 2026-12-25  
**Kind:** Design (#628, #629, #630, #631)  
**Design refs:** §24; amends ADR-0027 §5 and §6, ADR-0030 §2

## Context

ADR-0027 read a layout's plot settings by three assumptions of its own: the paper's origin is the sheet's lower left corner, a unit of the paper is a millimetre, and the rotation (73) turns the finished page. The DXF reference and ezdxf, which writes the paper's limits from the settings, say otherwise, and layouts from other programs came out wrong: borders cut off, sheets in inches 25.4 times too small, landscape sheets on an upright page. ADR-0030 read every `VIEWPORT` on a paper as a window, but programs write one more, numbered 1 (69): the paper's own, through which it is itself seen. The model was drawn across each imported sheet. No AutoCAD was at hand; the reading rests on the reference and on ezdxf 1.4.

## Decision

1. **The origin of the paper is the lower left corner of its printable area.** The sheet runs from minus the left and bottom margins (40, 41). The plot origin's offset (46, 47) is still taken as none.
2. **The paper's size and margins (40 to 45) are millimetres; its coordinates and its plot scale are in the unit of the paper** (72): inches when it is 0, millimetres otherwise. `1:1` on a sheet in inches is an inch of paper per unit.
3. **The sheet is as it is seen.** The rotation (73) says how the plotter holds the paper: for one or three quarters the sheet is the paper the other way round, and its margins go round with it. The page of a plot is that sheet, and nothing on it is turned. A rotation chosen in `PLOT` holds the paper the other way. The limits of the layout (10, 20, 11, 21), which another reader may take for the paper, are written from that same sheet: always for a layout made here, and for a kept one once its paper or its rotation is no longer the file's (`a_kept_layouts_limits_follow_its_paper`).
4. **A layout made here has no margins.** Then the sheet's corner is the origin for us and for every other program, no coordinate anyone has drawn or typed moves, and `MVIEW Fit` and the plot take the whole sheet.
5. **A layout an earlier version made is read as it was meant.** To 0.4.0 the writer gave a layout made here no plotter's name (2), margins of 7.5, 20, 7.5, 20, and limits from the origin, which no other program puts together. The reader takes such a layout as one with no margins and no rotation: the same sheet in the same place.
6. **The viewport numbered 1 is the paper's own, not a window.** It is left out on reading. On writing, a layout with windows gets one — the sheet about its own centre, at one to one — before them, and they are numbered from 2. A DWG has no numbers: there the first is the paper's when it shows the paper at itself. A file of ours to 0.4.0 numbered windows from 1: it is told by its header, which has no `$ACADMAINTVER`, and there a 1 is the paper's own only when it shows the paper at itself — and never on a layout made here (5), where `SHEETLAYOUT` at 1:1 makes such a window.

## Alternatives considered

- **Margins kept on a layout made here, its sheet from (−7.5, −20).** Every sheet drawn to the coordinates of its corner — a title block's, the AI's compositions, the tutorial's — would have to move, and the numbers a drafter types would no longer be measured from the paper's edge.
- **Our own reading kept, files converted on the way in and out.** Every entity on a layout from another program would be moved by its margins, and moved back on saving: coordinates that are not the file's, and rounding on each pass.
- **The page still turned by the rotation.** What a sheet is on screen and on paper would differ, and a landscape sheet would be read sideways.

## Consequences

- A sheet from another writer lies where it put it, in either unit, whichever way it is held (`layouts_from_another_writer_lie_where_it_put_them`, `a_sheet_lies_a_margin_before_the_origin_whichever_way_it_is_held`, `a_sheet_in_inches_is_measured_in_inches`).
- A layout version 0.4.0 saved keeps its sheet (`a_layout_an_earlier_version_saved_keeps_its_sheet_where_it_was`). It is no longer clipped at margins nobody set, and a page it turned is plotted as the sheet is seen.
- An imported sheet shows the model through its windows alone (`the_papers_own_viewport_is_no_window_and_is_written_before_them`, `a_window_an_earlier_version_numbered_1_is_still_a_window`).
- A layout from another program that an earlier version drew on from the sheet's corner keeps those coordinates, which are now measured from the printable area's.

## Revisit when

- The files are checked against AutoCAD (#232), which way round the margins go above all.
- The plot origin's offset is met in a file.
