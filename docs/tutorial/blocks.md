# Blocks: draw it once, use it everywhere

Bolts, doors, sockets, trees: most drawings show the same thing many times. A **block** is a drawing with a name that you place as one object, as often as you like. Change the block, and every place it is used changes with it.

## If you are starting here

This chapter needs nothing from the others except knowing how to give a command and answer it, as in [your first drawing](first-drawing.md). [Open the editor](https://cadslate2d.com/) and start an empty drawing:

```cad
NEW           Command:
```

If your last drawing is not saved, the program asks before it lets go of it.

## Make a block

Draw the head of an M8 bolt as seen from above: a hexagon 13 mm across its flats, and a circle for the 8 mm thread. `POLYGON` draws the hexagon round a circle that touches its sides, so the radius is half of 13:

```cad
POLYGON       Enter number of sides <4>:
6             Specify center of polygon or [Edge]:
0,0           …
C             Specify radius of circle:
6.5           Command:
CIRCLE        Specify center point for circle …
0,0           Specify radius of circle or [Diameter]:
4             Command:
```

Now make it a block. It needs a name and a **base point**, which is the point you will hold it by. For a bolt that is its centre:

```cad
BLOCK         Enter block name:
Bolt M8       Specify base point:
0,0           …
ALL           2 found, 2 total
Enter         Block "Bolt M8" defined from 2 objects.
```

It looks the same, but it is one object now. `ALL` chose everything in the drawing; you could have clicked the two instead.

## Place it

`INSERT` asks for the name, the place, a size, and an angle. Enter takes the size and the angle as they were drawn:

```cad
INSERT        Enter block name, or ~ for a file:
Bolt M8       Specify insertion point:
40,0          Specify scale factor <1>:
Enter         Specify rotation angle <0>:
Enter         Command:
INSERT        Enter block name, or ~ for a file:
Bolt M8       Specify insertion point:
40,30         Specify scale factor <1>:
Enter         Specify rotation angle <0>:
Enter         Command:
INSERT        Enter block name, or ~ for a file:
Bolt M8       Specify insertion point:
0,30          Specify scale factor <1>:
Enter         Specify rotation angle <0>:
Enter         Command:
ZOOM          …
E             Command:
```

Usually you place a block with the pointer, snapping to the centre of each hole. `COPY` and `ARRAY` work on blocks as well.

## Change all of them at once

The bolts should have a washer under them, 16 mm across. Draw the new version somewhere free, between the four:

```cad
CIRCLE        Specify center point for circle …
20,15         Specify radius of circle or [Diameter]:
8             Command:
POLYGON       Enter number of sides <4>:
6             Specify center of polygon or [Edge]:
20,15         …
C             Specify radius of circle:
6.5           Command:
CIRCLE        Specify center point for circle …
20,15         Specify radius of circle or [Diameter]:
4             Command:
```

![Four bolts, and between them a fifth with a washer](../images/tutorial-blocks-1.png)

Give it the same name, and say yes when the program asks whether to redefine the block:

```cad
BLOCK                             Enter block name:
Bolt M8                           Block "Bolt M8" already exists. Redefine it? [Yes/No] <No>:
Y                                 Specify base point:
20,15                             …
click the washer (28,15)          1 found, 1 total
click the hexagon (26.5,15)       1 found, 2 total
click the inner circle (24,15)    1 found, 3 total
Enter                             Block "Bolt M8" redefined from 3 objects.
```

![All five bolts have a washer](../images/tutorial-blocks-2.png)

Every bolt has its washer. In a drawing with two hundred of them, that is an hour saved.

## Blocks that carry words

A label has the same shape everywhere and different words. An **attribute** is a space for words in a block: you are asked for them each time you place it. Make a tag for the rooms of a floor plan. First its frame, and then two attributes. Each has a short name with no spaces, the question to ask, and the answer to offer:

```cad
RECTANG                   Specify first corner point:
70,0                      Specify other corner point:
110,16                    Command:
ATTDEF                    Enter attribute tag name:
ROOM                      Enter attribute prompt <none>:
Room name                 Enter default attribute value <none>:
Office                    Specify start point:
73,9                      Specify height <2.5>:
4                         Specify rotation angle <0>:
0                         Command:
ATTDEF                    Enter attribute tag name:
AREA                      Enter attribute prompt <none>:
Area in square metres     Enter default attribute value <none>:
10                        Specify start point:
73,3                      Specify height <2.5>:
3                         Specify rotation angle <0>:
0                         Command:
ZOOM                      …
E                         Command:
```

Put the three together. A box drawn from left to right takes them in one go:

```cad
BLOCK                                Enter block name:
Room tag                             Specify base point:
70,0                                 …
click below the frame, to its left (68,-3)    …
click above it, to its right (113,19)    3 found, 3 total
Enter                                Block "Room tag" defined from 3 objects.
```

Place one, and the program asks your two questions:

```cad
INSERT        Enter block name, or ~ for a file:
Room tag      Specify insertion point:
70,22         Specify scale factor <1>:
Enter         Specify rotation angle <0>:
Enter         Room name <Office>:
Kitchen       Area in square metres <10>:
12            Command:
```

![Two room tags beside the bolts; the upper one says Kitchen and 12](../images/tutorial-blocks-3.png)

To change the words later, type `ATTEDIT` and click the tag:

```cad
ATTEDIT                         Select block reference:
click the kitchen's tag (110,30)    Room name <Kitchen>:
Dining room                     Area in square metres <12>:
Enter                           Command:
```

## Groups, for things that belong together

A block is for a thing that repeats. When a few objects should only move together, a **group** is lighter: the objects stay what they are, and clicking one selects them all. Select first, and then group:

```cad
click one tag (110,30)
click the other (110,8)
GROUP                           …
Escape
```

`UNGROUP` lets them go again. To take a block apart into its lines and circles, use `EXPLODE`.

## Use another drawing, or a picture

- **A DXF or DWG file as a block.** At `INSERT`'s first question, type `~` and choose a file. It arrives as a block with the file's name.
- **A picture to draw over.** `IMAGEATTACH` places a photograph, a scan, or a page of a PDF in the drawing. It asks how wide the picture is in the drawing's units, so if you know that a scanned plan shows 12 m from edge to edge, answer `12m`, and what you trace is at true size. `IMAGEADJUST` fades it, so that your lines stand out.

## If something went wrong

- **The block lands far from the pointer.** Its base point is not on it. Make it again with a base point on the shape.
- **Clicking one part selects the whole.** It is a block or a group, and that is the purpose. `EXPLODE` or `UNGROUP` it if you need the parts.
- **The program did not ask for the words.** The attributes were not selected when you made the block. Make it again and include them.

## What you can do now

You can build a small library of your own. `WBLOCK` saves a block as a file, for use in other drawings.

Next come parts that change size by themselves: [constraints](constraints.md).
