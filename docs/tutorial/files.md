# Saving, opening, and sharing drawings

Your drawing is kept in the browser while you work, but a file on your computer is yours for good. In this chapter you save the plate, learn which format to give to whom, and find out what happens to a drawing when a tab closes by mistake.

## If you are starting here

Any drawing will do. For one with a bit of everything, download the finished sheet:

[plate-sheet.dxf](plate-sheet.dxf) is the plate with its dimensions and its layout, as [the chapter before](plotting.md) leaves it.

[Open the editor](https://cadslate2d.com/), press Ctrl+O, and choose the file. A small window says what was in it; close that with its ×, for it covers part of the drawing. That is all there is to opening a drawing, your own or someone else's.

## Save it

Press Ctrl+S, or type `SAVE`. What happens next depends on your browser:

- **Chrome, Edge, and Brave** ask where to put the file the first time. After that, Ctrl+S writes to the same file, as in any program.
- **Firefox and Safari** do not let a page write to your files. Every save is a new download, so look for the newest one in your downloads folder.

The status bar shows the drawing's name at the bottom, with a dot after it while there are changes no file holds.

## Choose the format

There are two kinds of file, and `SAVEAS`, or Ctrl+Shift+S, lets you choose:

| Format | Give it to |
| --- | --- |
| DXF | Laser, plasma, and water-jet cutters, and nearly every other drawing program |
| DWG | People who work in AutoCAD |
| PDF | Anyone who only needs to look or print. It comes from [`PLOT`](plotting.md), not from saving |

Save the plate as a DWG. The number is the year of the AutoCAD version it is written for, and later versions open it too:

```cad
SAVEAS        Save as or [DXF/DWG2000/DWG2004/DWG2007] <DXF>:
DWG2007       Command:
```

From then on Ctrl+S keeps the format you chose. To turn a DXF into a DWG, or the other way, open it and save it as the other: that is the whole conversion.

**For a cutter, send only what is to be cut.** Dimensions, notes, and the title block would be cut too. Make a copy with only the outline and the holes in it. `WBLOCK` writes the objects you select to a new file and leaves your drawing as it is.

## Open what others send you

Ctrl+O opens DXF files of any age, and DWG files of AutoCAD 2000 to 2008. **A DWG from AutoCAD 2010 or later does not open yet.** The program tells you so; ask the sender to save it as an AutoCAD 2007 DWG, or as a DXF.

If a file holds something this program does not draw, such as a 3D solid, a report says what was left out. Read it before you rely on the drawing. If you then save, the program warns you that the new file would lack those things. Keep the original.

When a drawing opens and looks empty, type `ZOOM` and `E`. Many drawings sit far from the origin.

## If the tab closes

A second after each change, the drawing is stored in this browser. If the tab closes or the computer stops before you have saved, open the editor again and it asks: **Recover** brings the drawing back, and **Discard** deletes it. A drawing that is still open in another tab is left alone.

This is a safety net and not a filing cabinet. It holds one drawing, on this computer, in this browser, and clearing the browser's data empties it. Save a file of anything you want to keep.

## Where your drawings go

Nowhere. The program runs in the page, and your files are read, changed, and saved on your computer, without being uploaded. The one exception is yours to choose: if you use [the AI](ai.md), what you write is sent, and what is in your drawing goes with it only after you agree, each time.

## Start another

`NEW` begins an empty drawing. If the one you have is not saved, it asks first. Save the plate now, because the next chapter begins that way.

## If something went wrong

- **Saving makes a new file each time.** That is how it works in Firefox and Safari. Use Chrome or Edge to write to one file.
- **You cannot find the file.** Look in your browser's list of downloads.
- **Someone cannot open your DWG.** Save it as `DWG2000`, or send a DXF.

## What you can do now

You can draw a part, change it, dimension it, print it, and hand it over. The chapters after this one are about working faster: [blocks](blocks.md) for things you draw again and again, [constraints](constraints.md) for parts that come in many sizes, and [the AI](ai.md) for drawings you would rather describe.

More about both formats is in [DWG and DXF files](../dwg-editor.md).
