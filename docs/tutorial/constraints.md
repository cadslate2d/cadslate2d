# Parts that change size by themselves

The plate of the first chapters is 120 wide. If a customer wants 150, you would stretch the outline, move two holes, and check the rest. With **constraints** you change one number. A constraint is a rule the drawing keeps: this side is level, these two are parallel, this length is 120. Change one, and everything moves to obey the others.

## If you are starting here

This chapter needs nothing from the others except knowing how to give a command and answer it, as in [your first drawing](first-drawing.md). [Open the editor](https://cadslate2d.com/) and start an empty drawing:

```cad
NEW           Command:
```

## Ready-made parts

`PLATE` draws a plate with its corners, its holes, and all its rules at once. Give it the sizes you know by now:

```cad
PLATE         Specify first corner:
0,0           Specify other corner or [Dimensions]:
120,80        Enter corner type or [Square/Fillet/Chamfer] <Square>:
F             Specify fillet radius <5>:
10            Specify corner hole diameter or [None] <None>:
9             Specify hole offset from the edges <10>:
15            Plate: 12 objects, 38 constraints.
```

See the whole of it, and then step back a little, because its sizes are written round the outside:

```cad
ZOOM          …
E             Command:
ZOOM          …
S             Enter a scale factor (2x, 0.5x):
0.7x          Command:
```

![A plate with small symbols beside its sides and arcs, and dimensions named d1, d2, and rad1](../images/tutorial-constraints-1.png)

The small symbols beside the lines are rules such as *level*, *parallel*, or *equal*. Rest the pointer on one to see what it joins. The dimensions with names are sizes, and those are yours to change. None of this is printed.

Ask for the list of sizes:

```cad
-PARAMETERS   Enter an option or [Edit/Rename/Delete/?] <Edit>:
?             dia1 = 9
```

That is the last line of twelve; scroll up for the others.

The width is `d1`. Make it 150:

```cad
-PARAMETERS   Enter an option or [Edit/Rename/Delete/?] <Edit>:
E             Enter name of parameter to edit:
d1            Enter value:
150           d1 = 150
ZOOM          …
E             Command:
ZOOM          …
S             Enter a scale factor (2x, 0.5x):
0.7x          Command:
```

![The same plate, wider; the holes are still 15 from the edges](../images/tutorial-constraints-2.png)

The holes went with the sides and are still 15 from each edge. The corners are still round.

Now ask for something impossible, a plate narrower than its own two round corners:

```cad
-PARAMETERS   Enter an option or [Edit/Rename/Delete/?] <Edit>:
E             Enter name of parameter to edit:
d1            Enter value:
12            The edit would break rad1 = 10.0000, …
```

The program refuses, names the rules that stand in the way, and leaves the plate as it was.

These parts are made the same way, and all of them are in the menu under Parametric › Parts:

| Command | The part |
| --- | --- |
| `PLATE` | A plate with square, round, or cut corners, and a hole near each |
| `SLOT` | A long hole with round ends |
| `HOLEPATTERN` | Holes in rows and columns |
| `BOLTCIRCLE` | Holes evenly spaced round a circle |
| `FLANGE` | A round or rectangular flange with its bore and its bolt holes |

For a flange and nothing else, there is a [page that makes one from a form](https://cadslate2d.com/flange-dxf-generator/).

## Your own rules

You can give rules to anything you draw. Clear the drawing, and sketch a crooked four-sided shape as one line of corners. `PLINE` keeps them together as one object:

```cad
ERASE         …
ALL           12 found, 12 total
Enter         Command:
PLINE         Specify start point:
0,0           …
70,6          …
64,46         …
-4,50         …
C             Command:
ZOOM          …
E             Command:
```

![A crooked four-sided shape](../images/tutorial-constraints-3.png)

Tell it that its bottom and top are level and that its sides are upright, clicking each in turn. After every click, that side straightens:

```cad
GCHORIZONTAL                      Select an object or [2Points] <2Points>:
click the bottom side (35,3)      Command:
GCVERTICAL                        Select an object or [2Points] <2Points>:
click the left side (-2,26)       Command:
GCHORIZONTAL                      Select an object or [2Points] <2Points>:
click the top side (30,48)        Command:
GCVERTICAL                        Select an object or [2Points] <2Points>:
click the right side (67,25.5)    Command:
```

It is a true rectangle now. Give it a width. `O` is for an object, whose length is measured; then say where the dimension is shown, and what it should be:

```cad
DCHORIZONTAL                      Specify first constraint point or [Object] <Object>:
O                                 Select object:
click the bottom side (35,3)      Specify dimension line location:
click a little above it (35,12)   Enter value for d1 <69>:
100                               d1 = 100
ZOOM                              …
E                                 Command:
```

And a height:

```cad
DCVERTICAL                        Specify first constraint point or [Object] <Object>:
O                                 Select object:
click the right side (82.5,25)    Specify dimension line location:
click a little to its left (70,25)    Enter value for d2 <45>:
60                                d2 = 60
ZOOM                              …
E                                 Command:
ZOOM                              …
S                                 Enter a scale factor (2x, 0.5x):
0.7x                              Command:
```

![A rectangle with the dimensions d1 = 100 and d2 = 60](../images/tutorial-constraints-4.png)

Your sketch is a part that is 100 by 60, and stays a rectangle whatever you do to it. That is the way to work: draw it roughly, then state the rules.

## The rules there are

They are in the menu under Parametric › Geometric Constraints. These are the ones you will use most:

| Command | What it keeps |
| --- | --- |
| `GCHORIZONTAL`, `GCVERTICAL` | A line level, or upright |
| `GCPARALLEL`, `GCPERPENDICULAR` | Two lines in the same direction, or square to each other |
| `GCEQUAL` | Two lines of the same length, or two circles of the same size |
| `GCCONCENTRIC` | Two circles on the same centre |
| `GCTANGENT` | A line or a curve touching another smoothly |
| `GCCOINCIDENT` | Two points together, such as the ends of two lines |

## If something went wrong

- **An edit is refused.** It would break a rule, and the message names which. Change that rule first, or remove it.
- **The part moved when you changed a size.** Nothing says where it is, only how large. `GCFIX` holds one point in its place.
- **The symbols are in your way.** `CONSTRAINTBAR` and `H` hides them, and `DCDISPLAY` and `H` hides the named dimensions. The rules still hold.
- **You want an ordinary drawing again.** `DELCONSTRAINT` removes the rules from what you select, and leaves the shape as it is.

## What you can do now

You can make a part once and sell it in ten sizes. Every constraint, with what it takes, is in the [command reference](../commands.md).

[The AI](ai.md) uses these rules too: ask it for a bracket or a flange, and the part it draws can be changed by its numbers.
