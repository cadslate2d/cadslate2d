# What CadSlate2D does

CadSlate2D is a free 2D CAD program that runs in a web page. You draw with commands, menus, or the pointer; you can also describe a drawing and have it drafted. There is nothing to install and no account to make, and your drawings stay on your computer.

This page lists everything in it. Each command leads to its entry in the [command reference](commands.md), and each part to the chapter that teaches it. If you have never used CAD, start with [the tutorial](tutorial/index.md) instead. If you know AutoCAD, read [what is the same and what is not](tutorial/autocad-users.md).

![CadSlate2D with a dimensioned plate, its layers, and the command line](images/screenshot.png)

## Draw

Learn it in [Your first drawing](tutorial/first-drawing.md) and [Exact sizes and positions](tutorial/precision.md).

| What | Commands |
| --- | --- |
| Lines, and many joined as one object | `LINE`, `PLINE` |
| Circles, arcs, and rings | `CIRCLE`, `ARC`, `DONUT` |
| Circles and arcs placed against others | `CONCENTRIC`, `TANARC` |
| Rectangles and regular polygons | `RECTANG`, `POLYGON` |
| Ellipses and smooth curves | `ELLIPSE`, `SPLINE` |
| Lines without end, to construct with | `XLINE`, `RAY` |
| Points, and points spaced along a curve | `POINT`, `PTYPE`, `DIVIDE`, `MEASURE` |
| Freehand strokes and revision clouds | `SKETCH`, `REVCLOUD` |

## Put it exactly where it belongs

Learn it in [Exact sizes and positions](tutorial/precision.md).

| What | Commands and keys |
| --- | --- |
| Typed positions: absolute, relative, by angle, by distance | [What you can type](commands.md#typing-menus-and-keys) |
| Millimetres, centimetres, metres, inches, or feet, and one typed into a drawing of another | `UNITS` |
| Snaps to ends, middles, centres, crossings, tangents, and more | `OSNAP`, F3 |
| Lines followed from a point you rested on | F11 |
| Level and upright, or fixed angles | F8, F10, `POLARANG` |
| A grid, and a pointer that keeps to it | `GRID`, `SNAP` |
| Isometric drawing, on three planes | `ISOPLANE` |

## Change it

Learn it in [Changing what you drew](tutorial/editing.md).

| What | Commands |
| --- | --- |
| Move, copy, turn, resize, and reflect | `MOVE`, `COPY`, `ROTATE`, `SCALE`, `MIRROR`, `ALIGN` |
| Repeat in rows, round a centre, along a curve, or filling an outline | `ARRAY`, `ARRAYPATH`, `ARRAYGRID` |
| Cut back, carry on, and copy alongside | `TRIM`, `EXTEND`, `OFFSET` |
| Round and bevel corners | `FILLET`, `CHAMFER` |
| Pull part of a drawing, or change a length | `STRETCH`, `LENGTHEN` |
| Break apart and join | `BREAK`, `JOIN`, `EXPLODE` |
| Edit polylines and curves | `PEDIT`, `SPLINEDIT` |
| Pull an object by its handles | [Grips](commands.md#grips) |
| Remove, take back, and do again | `ERASE`, `UNDO`, `REDO` |

What each does to each kind of object is in [the table of modify commands](modify-matrix.md).

## Choose, find, and measure

| What | Commands |
| --- | --- |
| Select by pointer, box, fence, or polygon | `SELECT` |
| Select by what objects are: their kind, layer, colour, or style | `QSELECT` |
| Keep objects together | `GROUP`, `UNGROUP`, `PICKSTYLE` |
| Copy and paste, also from one drawing to the next | `COPYCLIP`, `CUTCLIP`, `COPYBASE`, `PASTECLIP` |
| Measure distances, areas, and positions | `DIST`, `AREA`, `ID` |
| Read what an object is | `LIST` |
| Find and replace words | `FIND` |
| Move the view, and come back to it by name | `ZOOM`, `PAN`, `VIEW` |

## Keep it in order

Learn it in [Layers](tutorial/layers.md).

| What | Commands |
| --- | --- |
| Layers: hidden, frozen, locked, coloured, kept off the paper | `LAYER` |
| Layers by picking an object on them | `LAYISO`, `LAYUNISO`, `LAYOFF`, `LAYON`, `LAYFRZ`, `LAYTHW`, `LAYLCK`, `LAYULK`, `LAYMCUR` |
| Layers merged, deleted, and saved as they are | `LAYMRG`, `LAYDEL`, `LAYERSTATE` |
| Colours, linetypes, and lineweights | `COLOR`, `LINETYPE`, `LTSCALE`, `LWEIGHT` |
| Properties changed, or copied from another object | `CHPROP`, `MATCHPROP` |
| What is drawn over what | `DRAWORDER`, `TEXTTOFRONT`, `WIPEOUT` |
| Doubles, leftovers, and names cleaned up | `OVERKILL`, `PURGE`, `RENAME` |

## Say what it is

Learn it in [Dimensions, notes, and hatching](tutorial/annotation.md).

| What | Commands |
| --- | --- |
| Lengths, angles, radii, and diameters | `DIMLINEAR`, `DIMALIGNED`, `DIMANGULAR`, `DIMRADIUS`, `DIMDIAMETER` |
| Positions from a datum | `DIMORDINATE` |
| Many dimensions at once, in a chain or from one line | `QDIM`, `DIMCONTINUE`, `DIMBASELINE` |
| How dimensions look, all changed together | `DIMSTYLE` |
| Notes that point at something | `LEADER`, `MLEADER`, `MLEADEREDIT`, `MLEADERSTYLE` |
| Lines and paragraphs of text | `TEXT`, `MTEXT`, `TEXTEDIT`, `STYLE` |
| Solid and patterned fills | `HATCH`, `HATCHEDIT`, `BOUNDARY` |

## Draw it once, use it everywhere

Learn it in [Blocks](tutorial/blocks.md).

| What | Commands |
| --- | --- |
| Make a block, and place it many times | `BLOCK`, `INSERT` |
| Blocks that ask for the words on them | `ATTDEF`, `ATTEDIT` |
| Write part of a drawing to its own file | `WBLOCK` |
| Trace over a photo, a scan, or a page of a PDF | `IMAGEATTACH`, `IMAGE`, `IMAGEADJUST`, `IMAGEFRAME` |

## Parts that change size by a number

Learn it in [Constraints and parts](tutorial/constraints.md).

| What | Commands |
| --- | --- |
| Ready-made parts | `PLATE`, `SLOT`, `HOLEPATTERN`, `BOLTCIRCLE`, `FLANGE` |
| Rules for shape: level, parallel, tangent, equal, and more | `GEOMCONSTRAINT`, or directly `GCHORIZONTAL`, `GCVERTICAL`, `GCPARALLEL`, `GCPERPENDICULAR`, `GCTANGENT`, `GCCOINCIDENT`, `GCCONCENTRIC`, `GCCOLLINEAR`, `GCSYMMETRIC`, `GCEQUAL`, `GCFIX` |
| Rules for size | `DIMCONSTRAINT`, or directly `DCLINEAR`, `DCHORIZONTAL`, `DCVERTICAL`, `DCALIGNED`, `DCANGULAR`, `DCRADIUS`, `DCDIAMETER` |
| Every size by its name, to change it | `-PARAMETERS` |
| Rules shown, hidden, and removed | `CONSTRAINTBAR`, `DCDISPLAY`, `DELCONSTRAINT` |

If all you need is a flange to cut, [this page](https://cadslate2d.com/flange-dxf-generator/) makes its DXF from five numbers.

## Buildings and structures

You can type these commands, or [describe the building to the AI](tutorial/ai.md#give-a-brief-for-a-floor-plan).

| What | Commands |
| --- | --- |
| A floor plan from a list of rooms and their areas | `FLOORPLAN` |
| Its façades, and a section through it | `ELEVATION`, `BSECTION` |
| Walls with their thickness, and openings in them | `WALLS`, `DOOR`, `WINDOW` |
| A stair sized to be comfortable | `STAIR` |
| Members with a width from their centre lines, as in a truss | `MEMBERS` |

## Whole sheets, on paper

Learn it in [Printing to PDF](tutorial/plotting.md).

| What | Commands |
| --- | --- |
| A border and a title block | `TITLEBLOCK` |
| A layout at the sheet's exact scale, in one step | `SHEETLAYOUT` |
| Layouts and the windows on them | `LAYOUT`, `MVIEW`, `MSPACE`, `PSPACE`, `MODEL` |
| The standard views of a part, in projection | `PARTVIEWS` |
| Views placed on a sheet, and centred on it | `VIEWFRAME`, `CENTERVIEWS` |
| A bill of materials, with its balloons and notes | `BOMTABLE`, `BALLOON`, `NOTES` |
| A PDF, A4 to A0, Letter, or Tabloid, at an exact scale | `PLOT` |

## Files

Learn it in [Saving and sharing files](tutorial/files.md). Which versions open and save is in [DWG and DXF files](dwg-editor.md).

| What | Commands |
| --- | --- |
| Start, open, and save | `NEW`, `OPEN`, `SAVE` |
| Save as DXF, or as a DWG of AutoCAD 2000, 2004, or 2007 | `SAVEAS`, `DXFOUT` |
| A report of whatever a file held that this program does not | `OPEN` |
| The drawing given back after a closed tab | It asks when you return |

## Describe it instead

An optional assistant drafts what you ask for in plain words: a hole pattern, a parametric part, a floor plan, a section, or a sheet with its views and bill of materials. You can attach a sketch or a scan. What it answers is a proposal, checked by the program and shown on the canvas; accept it as one step, reject it, or say what to change.

It needs an account and a connection, and it is the only part that does. Learn what to write in [Drawing with the AI](tutorial/ai.md), and how it works in [the AI assistant](ai-assistant.md).

## Make it yours

| What | Commands |
| --- | --- |
| A dark or light screen, and the usual settings | `SETTINGS` |
| Your own short names for commands | `ALIASEDIT` |

## What it does not do

It has no 3D, no shared or online drawings, and no add-ons or scripts. It does not open DWG files of AutoCAD 2010 or later. [For AutoCAD users](tutorial/autocad-users.md#what-is-not-here) has the longer list, with what to do instead.

CadSlate2D is free software: its source is [on GitHub](../README.md).
