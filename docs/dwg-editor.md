# Open and edit DWG and DXF files in the browser

CadSlate2D is a free 2D CAD program that runs in a web page. Open a DWG or DXF drawing, look at it, measure it, change it, plot it to PDF, and save it again, with nothing to install and no account. The file is read by the page itself: it is not uploaded anywhere.

![CadSlate2D with a dimensioned plate, its layers, and the command line](images/screenshot.png)

## Open a drawing

1. Open the editor and choose **File › Open**, or press Ctrl+O.
2. Pick a `.dwg` or `.dxf` file.
3. The drawing appears with its layers, colours, linetypes, blocks, dimensions, hatches, and layouts. Anything in the file that CadSlate2D does not hold is counted and named in a report, never dropped silently.

## Which files it reads and writes

| Format | Opens | Saves |
| --- | --- | --- |
| DWG | AutoCAD 2000, 2004, and 2007/2008 | The same three versions |
| DXF | ASCII DXF of any release | ASCII DXF, release 2000 |

**A DWG from AutoCAD 2010 or later is not read yet.** The program says so by name when you open one. In the program that made it, save the drawing as an AutoCAD 2007 DWG, or as an ASCII DXF of any release, and open that.

Binary DXF, 3D solids, and pictures inside a DWG are not read either. The full lists, record by record, are in [what the DWG reader and writer do](dwg-matrix.md) and [what the DXF reader and writer do](dxf-matrix.md).

## Edit it

The editor works as classic command-driven CAD does: type `L` for a line, `TR` to trim, `O` to offset, `DLI` for a linear dimension, or use the menus and the toolbar, which run the same commands. Object snaps, tracking, grips, layers, blocks with attributes, text and dimension styles, hatches, constraints, and paper-space layouts with viewports are all there. [Everything it does](features.md) is on one page, and every command is in the [command reference](commands.md). If you are used to AutoCAD, read [what is the same and what is not](tutorial/autocad-users.md); if CAD is new to you, [the tutorial](tutorial/index.md) starts from nothing.

If you would rather say what you want, the optional [AI assistant](ai-assistant.md) turns a sentence into a drawing you accept or reject.

## Convert or print it

- **DWG to DXF, or DXF to DWG:** open the file, then **File › Save As** (Ctrl+Shift+S) and choose the format. [Saving and sharing files](tutorial/files.md) says which to give to whom.
- **DWG or DXF to PDF:** open the file, then **File › Plot** (Ctrl+P). Choose the paper, from A4 to A0, Letter, or Tabloid, and a scale or a fit to the page. For a sheet with a border and a title block, see [Printing to PDF](tutorial/plotting.md).

## Where your drawing goes

Nowhere. There is no server behind the editor: opening, editing, and saving all happen in your browser, and an unsaved drawing is kept there so a closed tab does not lose it. Only the AI assistant sends anything you write or draw, and it sends what is in your drawing only when you agree to it, for that request.

CadSlate2D is free software, under the AGPL; its source is [on GitHub](../README.md).
