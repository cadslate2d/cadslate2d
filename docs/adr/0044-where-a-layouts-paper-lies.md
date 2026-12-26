# ADR-0044: A layout's paper lies where every program puts it

**Status:** Accepted (2026-12-25)  
**Date:** 2026-12-25  
**Kind:** Design (#628, #629, #630, #631)  
**Design refs:** §24; amends ADR-0027 §5 and §6, ADR-0030 §2

## Context

ADR-0027 read a layout's plot settings by three assumptions of its own: the paper's origin is the sheet's lower left corner, a unit of the paper is a millimetre, and the rotation (73) turns the finished page. The DXF reference and ezdxf, which writes the paper's limits from the settings, say otherwise, and layouts from other programs came out wrong: borders cut off, sheets in inches 25.4 times too small, landscape sheets on an upright page. ADR-0030 read every `VIEWPORT` on a paper as a window, but programs write one more, numbered 1 (69): the paper's own, through which it is itself seen. The model was drawn across each imported sheet. No AutoCAD was at hand; the reading rests on the reference and on ezdxf 1.4.

## Decision

1. **The origin of the paper is the lower left corner of its printable area.** The sheet runs from minus the left and bottom margins (40, 41). The plot origin's offset (46, 47) is still taken as none.
2. **The paper's size and margins (40 to 45) are millimetres; its coordinates and its plot scale are in the unit of the paper** (72): inches when it is 0, millimetres otherwise. `1:1` on a sheet in inches is an inch of paper per unit. What is typed or measured on the paper is in that unit too, whatever the model is in — `1in` on a sheet in inches is one — and what a command draws to a size of its own, a title block, is turned into it; working in the model through a viewport, lengths are the model's (`Drawing::unit_in`).
3. **The sheet is as it is seen.** The rotation (73) says how the plotter holds the paper: for one or three quarters the sheet is the paper the other way round, and its margins go round with it. The page of a plot is that sheet, and nothing on it is turned. A rotation chosen in `PLOT` holds the paper the other way. The limits of the layout (10, 20, 11, 21), which another reader may take for the paper, are written from that same sheet: always for a layout made here, and for a kept one once its paper or its rotation is no longer the file's (`a_kept_layouts_limits_follow_its_paper`).
4. **A layout made here has no margins.** Then the sheet's corner is the origin for us and for every other program, no coordinate anyone has drawn or typed moves, and `MVIEW Fit` and the plot take the whole sheet.
5. **A layout an earlier version made is read as it was meant.** To 0.4.0 the writer gave a layout made here no plotter's name (2), margins of 7.5, 20, 7.5, 20, and limits from the origin, which no other program puts together. The reader takes such a layout as one with no margins and no rotation: the same sheet in the same place.
6. **The viewport numbered 1 is the paper's own, not a window.** It is left out on reading. On writing, every paper gets one — the sheet about its own centre, at one to one — before its windows, which are numbered from 2: a layout with no windows too, and the empty `Layout1` of a drawing that has none. Its `LAYOUT` names it as the active viewport (331), and its status (90) has the bit other programs always set (`0x8000`). Not every file says by a number which viewport it is: a DWG has none, a DXF may number the viewports of a sheet that was not on screen 0, and a file of ours to 0.4.0 — told by its header, which has no `$ACADMAINTVER` — numbered its windows from 1. There a viewport is the paper's own **only when the file says so and it looks it**:
   - *The file says so* when the `LAYOUT` does: it heads the viewports the layout lists, which a DWG has from R2004 on; or, in a file with no such list, it is the first on a sheet whose `LAYOUT` names one of the viewports there as active (331). A layout that says neither has said of none that it is the paper's.
   - *It looks it* when it shows the paper at itself, at 1:1, and has that bit, which tells other programs from our versions to 0.4.0: they never wrote it, nor a viewport for the paper, and their first is a window, which at 1:1 may show the model at itself too.
   - *And it lies over the paper*: its centre on the printable area, its frame around the whole sheet, margins and all. A library may put the first window on a layout at the head of that list. acadrust 0.6.9 does, and a window as it makes one is at the origin, at 1:1, with the bit: what its file says of that window and of the viewport it gives a bare sheet is the same, value for value (`a_viewport_nothing_tells_from_a_window_is_kept`). What else is on the sheet says nothing of the first. AutoCAD's own lies over its sheet in every file looked at, as ezdxf's and ours do; a window fitted to the printable area does not.

   **Any other is kept**, those two of acadrust's both, and another program's own zoomed in until its frame no longer covers the sheet: a sheet with its own viewport kept shows the model across it, which is seen and erased, where a window left out is lost without a word.

## Alternatives considered

- **Margins kept on a layout made here, its sheet from (−7.5, −20).** Every sheet drawn to the coordinates of its corner — a title block's, the AI's compositions, the tutorial's — would have to move, and the numbers a drafter types would no longer be measured from the paper's edge.
- **Our own reading kept, files converted on the way in and out.** Every entity on a layout from another program would be moved by its margins, and moved back on saving: coordinates that are not the file's, and rounding on each pass.
- **The viewport the `LAYOUT` names (331) as the paper's own.** It is the last one worked in, and says no more than that the layout has one. A drawing saved from another program with a model window active names that window, and its paper's own viewport would be read as one.
- **The first on the sheet, whatever the `LAYOUT` says.** The first window another writer put on a paper is then taken for the paper's own, and lost.
- **A mark of our own, in an `XRECORD` or the extended data.** It would say what a file of ours now says already, by its `LAYOUT` and where its paper's own lies, and nothing of another program's.
- **The page still turned by the rotation.** What a sheet is on screen and on paper would differ, and a landscape sheet would be read sideways.

## Consequences

- A sheet from another writer lies where it put it, in either unit, whichever way it is held (`layouts_from_another_writer_lie_where_it_put_them`, `a_sheet_lies_a_margin_before_the_origin_whichever_way_it_is_held`, `a_sheet_in_inches_is_measured_in_inches`), and is worked on in its unit (`a_length_typed_on_a_sheet_is_in_the_papers_unit`).
- A layout version 0.4.0 saved keeps its sheet (`a_layout_an_earlier_version_saved_keeps_its_sheet_where_it_was`). It is no longer clipped at margins nobody set, and a page it turned is plotted as the sheet is seen.
- An imported sheet shows the model through its windows alone (`the_papers_own_viewport_is_no_window_and_is_written_before_them`, `a_window_an_earlier_version_numbered_1_is_still_a_window`, `a_window_an_earlier_version_wrote_at_itself_is_still_a_window`), whichever was being worked in when it was saved (`a_sheet_saved_with_a_window_active_opens_with_its_windows_alone`), and the windows an independent writer put on a paper are all still there (`an_independent_writers_windows_are_kept_and_its_papers_own_is_not`). Every paper is written with a viewport of its own (`a_paper_with_no_windows_is_written_with_its_own_viewport`).
- A sheet from another program that version 0.4.0 read and saved carries that program's own viewport as a window, with nothing to tell it by. It is still one when opened now, and is erased by hand; the original file opens as it should.
- A layout from another program that an earlier version drew on from the sheet's corner keeps those coordinates, which are now measured from the printable area's.

## Revisit when

- The files are checked against AutoCAD (#232), which way round the margins go above all.
- The plot origin's offset is met in a file.
