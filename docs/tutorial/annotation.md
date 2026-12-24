# Dimensions, notes, and hatching

A shape alone does not tell a workshop what to make. In this chapter you add what does: dimensions, a note, and a second view that shows how thick the plate is. The program measures the sizes for you, so a dimension always says what is really drawn.

## If you are starting here

You need the plate on its layers from [the chapter before](layers.md). If it is not open, download it:

[plate-layers.dxf](plate-layers.dxf) is the plate as that chapter leaves it.

[Open the editor](https://cadslate2d.com/), press Ctrl+O, and choose the file. A small window says what was in it; close that with its ×, for it covers part of the drawing.

## Make room, and a layer

Dimensions go round the outside of the part. See the whole plate, and then zoom out until there is space beside it. `0.6x` means six tenths of the size it has now:

```cad
ZOOM          …
E             Command:
ZOOM          …
S             Enter a scale factor (2x, 0.5x):
0.6x          Command:
```

Dimensions and notes get a layer of their own, so that you can hide them:

```cad
LAYER         …
N             Enter name(s) for new layer(s):
Notes         1 layer created.
C             Enter colour (1-255 or a name):
green         Enter name(s) of layer(s) for colour 3:
Notes         1 layer set to colour 3.
S             Enter name of layer to make current:
Notes         Current layer: "Notes"
Enter         Command:
```

## The overall size

`DIMLINEAR` measures straight across or straight up. It wants two points to measure between, and then a place for the dimension line. For the width, take the lower end of each upright side, where the round corner begins:

```cad
DIMLINEAR                                 …
click the left side's lower end (0,10)    Specify second extension line origin:
click the right side's lower end (120,10)    …
click below the plate (60,-18)            Command:
```

You did not type 120: the program measured it. The two thin lines it drew down from the plate are the *extension lines*. Do the same for the height, from the bottom edge to the top one:

```cad
DIMLINEAR                                 …
click the bottom edge's left end (10,0)   Specify second extension line origin:
click the top edge's left end (10,80)     …
click to the left of the plate (-18,40)   Command:
```

## Where the holes are

Whoever drills the plate needs the position of a hole, and its size. Dimension its distance from the edge. The second point is the centre of the hole, which the snap finds:

```cad
DIMLINEAR                                 …
click the left side's lower end (0,10)    Specify second extension line origin:
click the lower left hole's centre (15,15)    …
click between it and the width (7,-9)     Command:
DIMLINEAR                                 …
click the bottom edge's left end (10,0)   Specify second extension line origin:
click the lower left hole's centre (15,15)    …
click between it and the height (-9,7)    Command:
```

Then the diameter of the middle hole. Click its edge between the red lines, so that you do not catch one of them, and then the place for the text:

```cad
DIMDIAMETER                               Select arc or circle:
click the middle hole's edge (70.6,50.6)  …
click up and to the right (90,56)         Command:
```

The four small holes are alike, and one dimension can speak for them all. `T` lets you write the text yourself, and `<>` stands for the measured size:

```cad
DIMDIAMETER                               Select arc or circle:
click the upper right hole's edge (105,60.5)    …
T                                         Enter dimension text <Ø9.00>:
4x <>                                     …
click to the right of the plate (127,72)    Command:
```

## Change all of them at once

The sizes read `120.00` and `80.00`, and those zeros promise more precision than you mean. How dimensions look is set in one place, the **dimension style**. Ask it for no decimals:

```cad
DIMSTYLE      …
P             Enter number of decimals (0 to 8) <2>:
0             "Standard": 0 decimals.
Enter         Command:
```

![The plate with its width, height, hole position, and hole diameters in green](../images/tutorial-annotation-1.png)

Every dimension changed. The style also sets the size of the text and the arrows: 2.5 mm, which suits a drawing printed at its true size.

## Point at something

The rounded corners need their radius. A **leader** is an arrow with a note at its end. Give the tip, then where the line goes, press Enter, and write:

```cad
LEADER                                Specify leader start point:
117.07,77.07                          Specify next point:
@10,8                                 Specify next point or [Undo]:
Enter                                 Enter leader text <none>:
4x R10                                Command:
```

The first point is the middle of the round corner. You could also have clicked it: the triangle marker finds the middle of an arc.

## Show the thickness

Seen from the front, a plate could be 1 mm thick or 50. Draw it again as if sawn through the middle and seen from the side. It is 6 mm thick, and the saw passes through the large hole, so the cut has a gap where the hole is:

```cad
LAYER         …
S             Enter name of layer to make current:
Outline       Current layer: "Outline"
Enter         Command:
RECTANG       Specify first corner point:
150,0         Specify other corner point:
156,80        Command:
LINE          Specify first point:
150,25        Specify next point or [Undo]:
156,25        Specify next point or [Undo]:
Enter         Command:
LINE          Specify first point:
150,55        Specify next point or [Undo]:
156,55        Specify next point or [Undo]:
Enter         Command:
LAYER         …
S             Enter name of layer to make current:
Notes         Current layer: "Notes"
Enter         Command:
```

This view is a **section**, and by custom the solid part that was cut is filled with slanted lines. `HATCH` fills an area: choose the pattern and its scale, and click inside. It finds the edges by itself:

```cad
HATCH                           …
P                               Enter a pattern name (? to list) <SOLID>:
ANSI31                          …
SC                              Specify scale for pattern <1>:
0.5                             …
click in the lower part (153,12)    Command:
```

It remembers the pattern, so the second area takes one click. Then dimension the thickness:

```cad
HATCH                           …
click in the upper part (153,68)    Command:
DIMLINEAR                                 …
click the section's lower left corner (150,0)    Specify second extension line origin:
click its lower right corner (156,0)      …
click below it (153,-9)                   Command:
```

## Write a title

`TEXT` writes one line. It asks where, how tall, and at what angle, and then for the words:

```cad
TEXT                            Specify start point of text or [Justify]:
0,105                           Specify height <2.5>:
5                               Specify rotation angle of text <0>:
0                               Enter text:
Mounting plate, steel, 6 mm     Command:
```

![The finished drawing: the plate with its dimensions and notes, and beside it the hatched section](../images/tutorial-annotation-2.png)

For a paragraph, use `MTEXT`: you draw a box, and the words wrap inside it. To change any text later, type `TEXTEDIT` and click it.

## If something went wrong

- **The dimension measured the wrong thing.** A snap took another point. Undo, zoom in, and look at the marker before you click.
- **It says `A line has no radius to dimension`.** You caught a centre line. Click the circle where nothing crosses it.
- **`DIMRADIUS` refuses the rounded corner.** The corner is part of the outline, not an arc of its own. That is why this chapter uses a leader there.
- **The hatch filled more than you wanted.** The area was not closed on every side, so it found a larger one. Look for a gap between two lines.
- **The text is tiny or huge.** The style's size does not suit the size of the part. `DIMSTYLE` and `SC` change every size in it together.

## What you can do now

The drawing says everything a workshop needs. There are more kinds of dimension, for angles, radii, and whole rows at once; they are in the Dimension menu and in the [command reference](../commands.md).

Leave it open. Next you put it on a sheet of paper.
