# Exact sizes and positions

A drawing is useful because it is exact: a machine will cut the hole where you put it. In this chapter you add five holes to the plate, using the two ways to place a point exactly: typing where it is, and letting the program find it on what you have drawn.

## If you are starting here

You need the plate from [the chapter before](first-drawing.md). If it is not open, [open the editor](https://cadslate2d.com/) and type:

```cad
RECTANG       Specify first corner point:
0,0           Specify other corner point:
120,80        Command:
```

Either way, bring the plate close enough to work on:

```cad
ZOOM          …
E             Command:
```

## Three ways to type a point

| You type | It means |
| --- | --- |
| `40,20` | The place 40 across and 20 up, counted from the origin |
| `@40,0` | 40 to the right of the last point you gave |
| `@40<90` | 40 away from the last point, in the direction 90° |

The `@` means "from the last point". You will use it most, because parts are described that way: *the next hole is 90 along*. Directions are angles that turn anticlockwise from the right: 0° is right, 90° is up, 180° is left.

Try all three by drawing a square inside the plate:

```cad
LINE          Specify first point:
40,20         Specify next point or [Undo]:
@40,0         Specify next point or [Undo]:
@40<90        Specify next point or [Close/Undo]:
@40<180       Specify next point or [Close/Undo]:
C             Command:
```

It was only practice, so undo it:

```cad
U             Command:
```

## Put in the corner holes

The four holes are 9 mm across, and each centre is 15 mm in from two edges. The first centre is therefore at `15,15`. A circle asks for its radius, but drawings usually give the diameter; `D` lets you type that instead.

```cad
CIRCLE        Specify center point for circle …
15,15         Specify radius of circle or [Diameter]:
D             Specify diameter of circle:
9             Command:
```

The next hole is 90 mm to the right. The last point you gave was the first hole's centre, so `@90,0` is measured from there. Pressing Enter at `Command:` starts the last command again, which saves typing its name:

```cad
Enter         Specify center point for circle …
@90,0         Specify radius of circle or [Diameter]:
4.5           Command:
```

This time you gave the radius, half of 9. The other two follow round the plate:

```cad
Enter         Specify center point for circle …
@0,50         Specify radius of circle or [Diameter]:
4.5           Command:
Enter         Specify center point for circle …
@-90,0        Specify radius of circle or [Diameter]:
4.5           Command:
```

![The plate with a hole near each corner](../images/tutorial-precision-1.png)

## Let the program find the point

The fifth hole goes in the exact middle. You could work out that it is `60,40`, but you can also let the drawing tell you. Draw a line from corner to corner; its middle is the middle of the plate.

Type `LINE`, then move the pointer near the lower left corner of the plate, without clicking. An orange square appears on the corner. That is an **object snap**: click now, and you get the corner exactly, even if your hand is a little off.

```cad
LINE                              Specify first point:
click the lower left corner (0,0)     Specify next point or [Undo]:
```

<!-- shot: hover 119,79 -->
![A line from the lower left corner follows the pointer to the upper right one, where an orange square marks the snap](../images/tutorial-precision-2.png)

```cad
click the upper right corner (120,80)     Specify next point or [Undo]:
Enter                                 Command:
```

Now draw the hole. Move the pointer near the middle of the line, and the marker is a triangle, for a midpoint:

```cad
CIRCLE                                Specify center point for circle …
click the middle of the line (60,40)  Specify radius of circle or [Diameter]:
15                                    Command:
```

The line has done its work, so erase it. Click it away from the circles, then press Enter to say you have chosen enough:

```cad
ERASE                                 …
click the line (30,20)                1 found, 1 total
Enter                                 Command:
```

![The plate with its four corner holes and the larger one in the middle](../images/tutorial-precision-3.png)

Snaps find the ends and middles of lines, the centres of circles, the four outermost points of a circle, and the places where things cross. The shape of the marker tells you which you have. F3 turns them all off and on; [the full list](../commands.md#object-snaps) is in the command reference.

## Point the way and type the length

There is one more way, and it is often the quickest: point in a direction and type how far. **ORTHO** makes it exact, by keeping the pointer level or upright. F8 turns it on and off.

```cad
LINE                              Specify first point:
20,30                             Specify next point or [Undo]:
F8                                <ORTHO on>
move the pointer right (36,31)
20                                Specify next point or [Undo]:
move the pointer up (39,48)
20                                Specify next point or [Close/Undo]:
C                                 Command:
F8                                <ORTHO off>
```

That made a triangle whose two short sides are level and upright, and 20 long. Undo it:

```cad
U             Command:
```

**POLAR**, on F10, is the gentler version. It leaves the pointer free, but catches it when it comes close to one of the usual angles, and shows the direction as a line. The two are never on together.

## Check your work

Measure instead of trusting your eyes. `DIST` tells you the distance between two points and changes nothing. Click near the centres of the two lower holes, and the snaps take the exact centres:

```cad
DIST                                Specify first point:
click the lower left hole (15,15)   Specify second point:
click the lower right one (105,15)  Distance = 90.0000 mm, …
```

## If something went wrong

- **A point landed in the wrong place.** You may have left out the `@`: `90,0` and `@90,0` are different places. Undo, and give it again.
- **The snap took the wrong point.** Two were close together. Zoom in with the wheel until they are apart; you can do that in the middle of a command.
- **Lines will only go level or upright.** ORTHO is still on. Press F8.

## What you can do now

You can place anything exactly, by its numbers or by what is already drawn. You can also type a length in another unit, such as `2.5cm` or `1in`, and the program converts it into the drawing's.

Leave the plate open. In the next chapter you find out how much of this you could have done with less typing.
