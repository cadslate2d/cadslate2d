# Your first drawing

In this chapter you give your first commands and draw the outline of a plate, 120 mm wide and 80 mm high. You also learn the two things that make trying safe: how to stop a command, and how to undo one.

[Open the editor](https://cadslate2d.com/) in a tab of its own, and keep this page beside it.

## What is on the screen

<!-- shot: window -->
![The editor: menus and tools at the top, the drawing area in the middle, panels on the right, and the command line at the bottom](../images/tutorial-first-drawing-1.png)

- **The drawing area** is the large dark space with a grid. It has no edges: you draw at true size, however large, and move your view about.
- **The command line** is at the bottom. It is where the program asks you questions and you answer them. Look there whenever you are not sure what to do.
- **The menus and the tools** along the top run commands with a click. They run the same commands you can type.
- **The panels** on the right, for layers, properties, and the AI, can wait.

Every place in the drawing has two numbers. The first, x, says how far right it is; the second, y, how far up. They are written with a comma between: `120,80` is 120 to the right and 80 up. The place `0,0` is called the origin, and is in the middle of the screen when you start. One unit is one millimetre, unless you change it.

## Draw with a command

Type `LINE` and press Enter. You do not have to click the command line first; just type. Then give the four corners of the plate, pressing Enter after each:

```cad
LINE          Specify first point:
0,0           Specify next point or [Undo]:
120,0         Specify next point or [Undo]:
120,80        Specify next point or [Close/Undo]:
0,80          Specify next point or [Close/Undo]:
C             Command:
```

That is how every command goes. You name it, it asks, you answer, and when it has all it needs it stops. `Command:` means the program is waiting for a new command.

The words in square brackets are options, other answers you may give. Choose one by typing its capital letters: `C` chose `Close`, which drew the last side back to the start.

The Space bar does the same as Enter here, and is quicker to reach. Most commands also have a short name: `L` is `LINE`.

## See all of it

The plate is small on the screen. Bring it closer:

```cad
ZOOM          …
E             Command:
```

`E` is for `Extents`: everything you have drawn, as large as it fits. The dots stand for a long prompt, or the end of one, that this page leaves out.

![Four lines make a rectangle that fills the drawing area](../images/tutorial-first-drawing-2.png)

With a mouse, roll the wheel to zoom in and out where the pointer is, hold the wheel down and drag to slide the view, and double-click it to see everything. Zooming never changes the drawing, only how close you are to it.

## Take it back

Type `U` and press Enter:

```cad
U             Command:
```

All four lines go, because one `LINE` command drew them. `U` undoes the last command, and you can repeat it to go further back. Ctrl+Z does the same, and Ctrl+Y puts back what you undid. So try things: nothing you do here is hard to reverse.

## A quicker way

A rectangle has its own command, which needs only two opposite corners:

```cad
RECTANG       Specify first corner point:
0,0           Specify other corner point:
120,80        Command:
```

It looks the same as before, but it is not. Click its bottom edge:

```cad
click the bottom edge (60,0)
```

![The whole rectangle is highlighted, with a small square at each corner](../images/tutorial-first-drawing-3.png)

All four sides light up, because this is one object and not four lines. That will save you work later. Press Escape to let go of it:

```cad
Escape        Command:
```

## Draw by pointing

You can answer with the mouse instead. Draw a circle anywhere inside the plate: one click for its centre, one for its size.

```cad
CIRCLE                           Specify center point for circle …
click inside the plate (60,40)   Specify radius of circle or [Diameter]:
click a little way off (80,40)   Command:
```

Pointing is quick, but the circle is only roughly where you wanted it. The next chapter shows how to be exact both ways. For now, undo the circle and keep the plate:

```cad
U             Command:
```

## If something went wrong

- **The program says `Unknown command`.** The name was mistyped. Nothing happened, so type it again.
- **It says `A point is required`.** It wanted two numbers with a comma between them. For decimals use a point: `12.5,40`.
- **It asks for something you did not expect.** You are inside another command. Press Escape until you see `Command:`, then start again.
- **You cannot see your drawing.** Type `Z`, Enter, `E`, Enter.

## What you can do now

You can start a command, read what it asks, answer by typing or pointing, stop it with Escape, and undo it. Every other command works the same way.

The editor keeps your drawing in this browser as you go, and offers it back if the tab closes. To keep a file of your own, press Ctrl+S. Leave the plate open for the next chapter.

For more, see [typing, menus, and keys](../commands.md#typing-menus-and-keys) in the command reference.
