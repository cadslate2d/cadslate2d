# Printing to PDF, at the right scale

You draw at true size and print on paper of a fixed size. The **scale** joins the two: at 1:1 the plate is as large on paper as in steel, and at 1:2 it is half that. In this chapter you make a PDF in a minute, and then a proper sheet with a border, a title block, and an exact scale.

## If you are starting here

You need the dimensioned plate from [the chapter before](annotation.md). If it is not open, download it:

[plate-dimensioned.dxf](plate-dimensioned.dxf) is the drawing as that chapter leaves it.

[Open the editor](https://cadslate2d.com/), press Ctrl+O, and choose the file. A small window says what was in it; close that with its ×, for it covers part of the drawing.

## The quick way

`PLOT` makes a PDF. It asks five things and offers an answer for each. Say A4 paper, and press Enter for the rest:

```cad
PLOT          …
A4            Plot area or [Extents/Window] <Extents>:
Enter         Scale, as 1:N or [Fit] <Fit>:
Enter         Plot lineweights? [Yes/No] <Yes>:
Enter         Colour or monochrome? [Colour/Monochrome] <Colour>:
Enter         Plotting the extents of model space on A4, to fit.
```

Your browser downloads the PDF. `Fit` made the drawing as large as the page allows, which is good for a look and bad for measuring: the scale is whatever it came to be. To be exact, answer `1:1` or `1:2` instead. A drawing you hand to someone deserves more, and that is the rest of this chapter.

## A border and a title block

A technical drawing sits inside a border, with a box in the lower right corner that says what it is, who drew it, and at which scale. `TITLEBLOCK` draws both, sized for the paper you name. An A4 sheet on its side is 297 mm wide and 210 high, so at 1:1 the plate and its section fit with room to spare:

```cad
TITLEBLOCK        Paper size? [A4/A3/A2/A1/A0] <A3>:
A4                Orientation? [Landscape/Portrait] <Landscape>:
L                 Specify the scale, 1:N <1>:
1                 Enter the title:
Mounting plate    Enter the drawing's number:
PL-01             Enter who drew it:
Enter             Enter the date:
Enter             Enter the sheet <1/1>:
Enter             Which projection? [First/Third] <First>:
Enter             Specify the sheet's lower left corner <0,0>:
-75,-75           A4 landscape sheet drawn as TITLE-1, at 1:1.
```

Give your name and the date if you like; Enter leaves them empty. The last answer places the sheet's corner to the left of the plate and below it, so that the drawing sits in the middle. See the result:

```cad
ZOOM          …
E             Command:
```

![The drawing inside a border, with a title block in the lower right corner](../images/tutorial-plotting-1.png)

**When a part is too large for the paper**, change the scale and not the part. A shelf 1,200 wide fits an A4 sheet at 1:10: answer `10`, and the border is drawn ten times larger around it. Dimensions still say 1200, but their text must be ten times larger too, or it prints too small to read. `DIMSTYLE`, `SC`, `10` does that.

## Put it on paper

So far you have worked in the **model**, the endless space where things have their true size. A **layout** is a sheet of paper that shows the model through a window, called a *viewport*. `SHEETLAYOUT` makes the layout that belongs to your title block, at its scale:

```cad
SHEETLAYOUT   Layout PL-01: A4 landscape, the sheet through one viewport at 1:1.
```

A tab named `PL-01` appears at the bottom, beside `Model`. Click it to go there, or type:

```cad
LAYOUT        …
S             Enter layout to go to:
PL-01         Command:
ZOOM          …
E             Command:
```

<!-- shot: window -->
![The layout PL-01: the edge of the paper with the drawing on it, and the tabs Model and PL-01 at the bottom](../images/tutorial-plotting-2.png)

This is the sheet as it will print. The drawing is not copied here: change the plate in the model, and the sheet shows the change.

## Plot the sheet

On a layout, `PLOT` already knows the paper and the scale. Press Enter at every question:

```cad
PLOT          …
Enter         Plot area or [Layout/Extents/Window] <Layout>:
Enter         Scale, as 1:N or [Fit] <1:1>:
Enter         Plot rotation in degrees <0>:
Enter         Plot lineweights? [Yes/No] <Yes>:
Enter         Colour or monochrome? [Colour/Monochrome] <Colour>:
Enter         Plotting the sheet of layout "PL-01" on A4, at 1:1.
```

Open the PDF and print it, and choose *Actual size* or *100 %* in your printer's window, never *Fit to page*. Then lay a ruler on the paper: the plate is 120 mm wide.

Go back to the model, with its tab or by typing:

```cad
MODEL         Command:
```

## More windows

A layout can have several viewports, such as the whole part in one and a detail in another. On the layout, `MVIEW` makes one from two corners, showing the whole model as large as it fits. `MSPACE` lets you work inside a window, and `PSPACE` brings you back to the paper. The scale of a window made this way is whatever fits, so keep `SHEETLAYOUT` for sheets that someone will measure.

## If something went wrong

- **The plot is empty, or the drawing is a speck.** Something was drawn far away by accident, and the extents include it. Type `ZOOM`, `E` in the model, and erase what does not belong.
- **`SHEETLAYOUT` made nothing.** It needs a title block made with `TITLEBLOCK`.
- **The paper measures wrong.** The printer scaled the page. Print at 100 %.
- **Lines are thinner than you expected.** Give the outline's layer a larger lineweight, and answer `Yes` to plotting lineweights.

## What you can do now

You have taken a part from an empty screen to a sheet that a workshop can work from. That is the whole path, and everything after this makes it quicker.

One thing is left: keeping it. Leave the drawing open for the next chapter.
