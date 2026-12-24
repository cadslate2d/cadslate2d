# Changing what you drew

People who draw for a living spend more time changing things than drawing them. In this chapter you select objects in several ways, repeat a hole instead of drawing it again, and round the corners of the plate.

## If you are starting here

You need the plate and its five holes from [the chapter before](precision.md). If they are not open, [open the editor](https://cadslate2d.com/) and type:

```cad
RECTANG       Specify first corner point:
0,0           Specify other corner point:
120,80        Command:
CIRCLE        Specify center point for circle …
15,15         Specify radius of circle or [Diameter]:
4.5           Command:
CIRCLE        Specify center point for circle …
105,15        Specify radius of circle or [Diameter]:
4.5           Command:
CIRCLE        Specify center point for circle …
105,65        Specify radius of circle or [Diameter]:
4.5           Command:
CIRCLE        Specify center point for circle …
15,65         Specify radius of circle or [Diameter]:
4.5           Command:
CIRCLE        Specify center point for circle …
60,40         Specify radius of circle or [Diameter]:
15            Command:
```

Either way, bring the plate close enough to work on:

```cad
ZOOM          …
E             Command:
```

## Choose what to change

Click an object to select it. Click others to add them, and Shift+click one to take it out. Escape lets go of everything.

For many at once, draw a box: click an empty place, then click the opposite corner. **Which way you draw it matters.**

- **Left to right** takes only what is wholly inside the box.
- **Right to left** takes everything the box touches.

Try the first, from below the plate on the left to above its middle:

```cad
click below the plate, to its left (-10,-3)
```

<!-- shot: hover 50,83 -->
![A blue box, drawn from left to right, over the left half of the plate](../images/tutorial-editing-1.png)

```cad
click just above the plate (50,83)
```

Two holes are selected. The outline is not, because part of it is outside the box. Draw the same box the other way and the outline is selected too, because the box touches it:

```cad
Escape
click just above the plate (50,83)
click below it, to its left (-10,-3)
Escape
```

## Pull it by its grips

A selected object shows small squares, its **grips**. Click one, and it turns red and follows the pointer until you say where it goes. A circle's outer grips set its size. Make the middle hole larger by 5:

```cad
click the big hole's edge (75,40)
click the grip there (75,40)      Specify stretch point:
```

<!-- shot: hover 80,40 -->
![The middle hole with its grips; the right one is red, and the circle grows with the pointer](../images/tutorial-editing-2.png)

```cad
@5,0                              Command:
Escape
```

`@5,0` moved the grip 5 to the right of where it was. The plate wants the hole as it was, so undo that:

```cad
U             Command:
```

## Draw it once, repeat it

You placed four small holes one by one. You only had to draw the first. Erase the other three:

```cad
ERASE                               …
click the lower right hole (105,19.5)    1 found, 1 total
click the upper right one (105,69.5)     1 found, 2 total
click the upper left one (15,69.5)       1 found, 3 total
Enter                               Command:
```

**Copy** the hole that is left, 50 up. The first point you give is where you take hold of it, and the second is where you put it down:

```cad
COPY                                …
click the hole's edge (15,19.5)     1 found, 1 total
Enter                               Specify base point:
click its centre (15,15)            Specify second point:
@0,50                               Specify second point:
Enter                               Command:
```

`COPY` goes on asking, so that you can place several; Enter ends it. `MOVE` asks the same questions, and takes the object along instead of leaving one behind.

Then **mirror** both holes across the middle of the plate. The mirror line runs from the middle of the bottom edge to the middle of the top one, and the snaps find both:

```cad
MIRROR                              …
click the lower hole's edge (15,19.5)    1 found, 1 total
click the upper hole's edge (15,69.5)    1 found, 2 total
Enter                               Specify first point of mirror line:
click the middle of the bottom edge (60,0)    Specify second point of mirror line:
click the middle of the top edge (60,80)      Erase source objects? [Yes/No] <No>:
Enter                               Command:
```

The answer in angle brackets, `<No>`, is the one you get by pressing Enter alone.

There is a quicker way still. Undo both, and make a grid of holes with a single **array**: 2 rows 50 apart, and 2 columns 90 apart.

```cad
U                                   Command:
U                                   Command:
ARRAY                               …
click the hole's edge (15,19.5)     1 found, 1 total
Enter                               …
R                                   …
2                                   …
2                                   Specify the distance between rows:
50                                  Specify the distance between columns:
90                                  2 rows by 2 columns: 3 copies made.
```

For two holes, copy. For a symmetrical part, mirror. For a regular pattern, array.

## Round the corners

`FILLET` rounds a corner to a radius. Set the radius to 10, and then choose `P`, for a polyline, to round all the corners of one object together:

```cad
FILLET                              Select first object or [Radius/Polyline]:
R                                   Specify fillet radius <0>:
10                                  Select first object or [Radius/Polyline]:
P                                   Select polyline:
click the plate's edge (60,0)       4 corners filleted, 0 skipped.
```

![The finished plate, its four corners rounded](../images/tutorial-editing-3.png)

This is where drawing the outline as one rectangle saved you work. To round one corner only, click its two sides instead. `CHAMFER` is the same command for a corner cut off straight.

## Trim what sticks out

Much of drawing is running lines too long on purpose and then cutting them back. Draw two that cross, between the big hole and the ones on the right:

```cad
LINE          Specify first point:
80,28         Specify next point or [Undo]:
98,52         Specify next point or [Undo]:
Enter         Command:
LINE          Specify first point:
80,52         Specify next point or [Undo]:
98,28         Specify next point or [Undo]:
Enter         Command:
```

`TRIM` first asks which objects to cut against. Enter alone means all of them. Then click each piece you want gone; before you click, it shows in red.

```cad
TRIM                                …
Enter                               Select object to trim:
```

<!-- shot: hover 95,48 -->
![Two crossed lines on the plate; the end under the pointer is red](../images/tutorial-editing-4.png)

```cad
click the upper right end (95,48)   Select object to trim:
Enter                               Command:
```

`EXTEND` is the opposite, and lengthens a line until it meets another. Undo the practice lines:

```cad
U             Command:
U             Command:
U             Command:
```

## The rest of the set

All of these work the same way: name the command, select, press Enter, answer.

| Command | What it does |
| --- | --- |
| `MOVE` (`M`) | Takes objects from one point to another |
| `ROTATE` (`RO`) | Turns them about a point, by an angle |
| `SCALE` (`SC`) | Makes them larger or smaller about a point: `2` doubles them, `0.5` halves them |
| `OFFSET` (`O`) | Draws a parallel copy at a distance, inside or outside |
| `STRETCH` (`S`) | Moves one end of a shape and leaves the other: draw the box from right to left |

You can also select first and give the command after; it then uses what you selected.

## If something went wrong

- **The command changed nothing.** You probably did not press Enter after selecting. The prompt goes on saying `Select objects` until you do.
- **`FILLET` did not round the corner.** Its radius is still 0, or larger than the sides leave room for. Type `R` and give another.
- **The wrong object was selected.** Shift+click it to take it out, or press Escape and start again.

## What you can do now

The plate is finished, and you can draw and change most flat parts. What each command does to each kind of object is in the [command reference](../commands.md). Its menus are also a good way to explore: Draw, Modify, and Dimension hold what comes next.

To print the plate, choose File › Plot. To have it cut, choose File › Save As and DXF, which is the format most laser and plasma shops ask for.
