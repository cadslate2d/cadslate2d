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
6. **The viewport numbered 1 is the paper's own, not a window.** It is left out on reading. On writing, every paper gets one — the sheet about its own centre, at one to one — before its windows, which are numbered from 2: a layout with no windows too, and the empty `Layout1` of a drawing that has none. Its `LAYOUT` names it as the active viewport (331), and its status (90) has the bit other programs always set (`0x8000`). Not every file says by a number which viewport it is: a DWG has none, a DXF may number the viewports of a sheet that was not on screen 0, and a file of ours to 0.4.0 — told by its header, which has no `$ACADMAINTVER` — numbered its windows from 1. There a viewport is the paper's own **only when the file says so**, by its name or by its place:
   - *By its name.* An R2000 DWG has a table of viewport entity headers. AutoCAD lists there the viewports of the paper last on screen and names the paper's own `1`, its number, and the windows nothing. We write the table so too, and only when every paper's first viewport is numbered 1: a file with these names is taken to say it of the other sheets (below), and the records we write may be another program's, whose sheets need not have one. From R2004 on, a `LAYOUT` of ours lists its viewports, the paper's own first, when it has one numbered 1, and none when it has not. One named so, in either way, is the paper's own whatever it shows — the paper may have been zoomed in on — as one numbered 1 is.
   - *By its place, where it looks it too.* The first on a sheet is the paper's own, one of these saying so and no other:
     - An R2000 DWG names the one on another sheet: the others have theirs first.
     - A DWG from R2004 on names the program that wrote it (`AcDb:AppInfo`). AutoCAD gives every paper a viewport of its own, before any window, and lists those of the sheet last on screen alone: there it is the first the `LAYOUT` lists or, where it lists none, the first on the sheet. Our own name says no such thing, since what we write may be another program's records: only the `LAYOUT`'s list does. Of another program nothing is known.
     - A DXF of another program that numbers one viewport 1 numbers those of a sheet not on screen 0, the paper's own first, as AutoCAD writes them; the `LAYOUT` must name one of them as active (331).

     It looks it when it shows the paper at itself, at 1:1, lies over the paper — its centre on the printable area, its frame around the whole sheet, margins and all — and has that status bit, which tells other programs from our versions to 0.4.0: they never wrote it, nor a viewport for the paper, and their first is a window.

   **How it looks is never enough.** A window over the whole of a sheet with no margins, showing at 1:1 the part of the model that lies as the sheet does, is the paper's own in every value its record and its `LAYOUT` have (`acadrust-window-over-the-sheet`). acadrust 0.6.9 puts a sheet's first window at the head of the layout's list, and what its file says of that window and of the viewport it gives a bare sheet is the same, value for value (`a_viewport_nothing_tells_from_a_window_is_kept`). **So where the file does not say, every viewport is kept**, the paper's own too: kept, it shows the model across the sheet, which is seen and erased, where a window left out is lost without a word.

## Alternatives considered

- **Margins kept on a layout made here, its sheet from (−7.5, −20).** Every sheet drawn to the coordinates of its corner — a title block's, the AI's compositions, the tutorial's — would have to move, and the numbers a drafter types would no longer be measured from the paper's edge.
- **Our own reading kept, files converted on the way in and out.** Every entity on a layout from another program would be moved by its margins, and moved back on saving: coordinates that are not the file's, and rounding on each pass.
- **The viewport the `LAYOUT` names (331) as the paper's own.** It is the last one worked in, and says no more than that the layout has one. A drawing saved from another program with a model window active names that window, and its paper's own viewport would be read as one.
- **The first on the sheet, whatever the `LAYOUT` says.** The first window another writer put on a paper is then taken for the paper's own, and lost.
- **The first that lies over the whole sheet and shows the paper at itself, whoever wrote it.** It opens sheets from any program with their windows alone, and loses a window that lies and looks so.
- **A mark of our own, in an `XRECORD` or the extended data.** The formats have a place for what it would say, which other programs read: the number in a DXF, the table in an R2000 DWG, and from R2004 the `LAYOUT`'s list, which we fill as AutoCAD does.
- **The page still turned by the rotation.** What a sheet is on screen and on paper would differ, and a landscape sheet would be read sideways.

## Consequences

- A sheet from another writer lies where it put it, in either unit, whichever way it is held (`layouts_from_another_writer_lie_where_it_put_them`, `a_sheet_lies_a_margin_before_the_origin_whichever_way_it_is_held`, `a_sheet_in_inches_is_measured_in_inches`), and is worked on in its unit (`a_length_typed_on_a_sheet_is_in_the_papers_unit`).
- A layout version 0.4.0 saved keeps its sheet (`a_layout_an_earlier_version_saved_keeps_its_sheet_where_it_was`). It is no longer clipped at margins nobody set, and a page it turned is plotted as the sheet is seen.
- An imported sheet shows the model through its windows alone (`the_papers_own_viewport_is_no_window_and_is_written_before_them`, `a_window_an_earlier_version_numbered_1_is_still_a_window`, `a_window_an_earlier_version_wrote_at_itself_is_still_a_window`), whichever was being worked in when it was saved (`a_sheet_saved_with_a_window_active_opens_with_its_windows_alone`), and every window an independent writer put on a paper is still there (`every_viewport_of_a_writer_that_does_not_say_which_is_the_papers_is_kept`). An R2000 file of ours names its paper's own as AutoCAD's do (`an_r2000_file_names_its_papers_own_viewport`). A sheet written from records that give it none keeps its window, however it lies (`a_window_on_a_sheet_written_without_its_own_viewport_is_kept`). Every paper is written with a viewport of its own (`a_paper_with_no_windows_is_written_with_its_own_viewport`).
- The paper's own viewport is left out whatever it shows where the file names it (`a_paper_zoomed_in_on_is_no_window_where_the_file_names_its_own_viewport`). From R2004 on AutoCAD's does not: one whose paper was zoomed in on when it was saved, so that its frame no longer covers the sheet, opens with it as a window, to be erased.
- A sheet in a DWG from a program that is neither AutoCAD nor this one, and does not say which viewport is the paper's, opens with that viewport as a window over it, to be erased. A program found to put its paper's own first can be added beside AutoCAD in `crates/cad-dwg/src/papers.rs`, with a file of its own to show it.
- A sheet from another program that version 0.4.0 read and saved carries that program's own viewport as a window, with nothing to tell it by. It is still one when opened now, and is erased by hand; the original file opens as it should.
- A layout from another program that an earlier version drew on from the sheet's corner keeps those coordinates, which are now measured from the printable area's.

## Revisit when

- The files are checked against AutoCAD (#232), which way round the margins go above all.
- The plot origin's offset is met in a file.
