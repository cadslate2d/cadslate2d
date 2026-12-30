# Layers: keeping a drawing in order

A drawing soon holds different kinds of things: the outline of the part, its holes, centre lines, notes. **Layers** keep them apart. Think of clear sheets laid over each other, each holding one kind of thing. In this chapter you put the plate on layers, so that each kind has its own colour and can be hidden or protected with one click.

## If you are starting here

You need the finished plate from [the chapter before](editing.md). If it is not open, download it:

[plate.dxf](plate.dxf) is the plate as that chapter leaves it.

[Open the editor](https://cadslate2d.com/), press Ctrl+O, and choose the file. A small window says what was in it; close that with its ×, for it covers part of the drawing. Either way, bring the plate close enough to work on:

```cad
ZOOM          …
E             Command:
```

## Make the layers

Every drawing starts with one layer, called `0`, and everything you have drawn is on it. Make three more with the `LAYER` command. It takes several names at once, with commas between, and goes on asking until you press Enter alone:

```cad
LAYER                   …
N                       Enter name(s) for new layer(s):
Outline, Holes, Axes    3 layers created.
```

`Axes` is for centre lines, which show where a round thing has its middle. Give each layer a look of its own while the command is still running. A colour first, and then the layer that gets it:

```cad
C             Enter colour (1-255 or a name):
cyan          Enter name(s) of layer(s) for colour 4:
Holes         1 layer set to colour 4.
C             Enter colour (1-255 or a name):
red           Enter name(s) of layer(s) for colour 1:
Axes          1 layer set to colour 1.
```

Centre lines are drawn with long and short dashes, so that nobody takes them for an edge. That pattern is a **linetype**, and its name is `Center`:

```cad
LT            Enter linetype (a loaded name):
Center        Enter name(s) of layer(s) for that linetype:
Axes          1 layer set to linetype Center.
```

Last, the outline of a part is usually printed with a thicker line than the rest. That is its **lineweight**, in millimetres on paper:

```cad
LW            Enter lineweight (mm or Default):
0.5           Enter name(s) of layer(s) for lineweight 0.50 mm:
Outline       1 layer set to lineweight 0.50 mm.
Enter         Command:
```

<!-- shot: layers; window -->
![The Layers panel at the right lists the layers 0, Outline, Holes, and Axes, each with its colour, linetype, and lineweight](../images/tutorial-layers-1.png)

The **Layers** panel on the right now lists all four; scroll it, or drag its lower edge down, if you do not see them all. It does the same work by mouse: `+` makes a layer, and a click on a colour, a linetype, or a lineweight opens the choices. Use whichever you like; the panel types these same commands for you.

## Move things to their layers

New layers are empty, and the plate is still on layer `0`. `CHPROP`, for *change properties*, moves objects over. Start with the outline:

```cad
CHPROP                          …
click the plate's edge (60,0)   1 found, 1 total
Enter                           Enter property to change or [Color/LAyer/LType/LWeight]:
LA                              Enter new layer name:
Outline                         1 object changed to layer "Outline".
Enter                           Command:
```

Then the five holes. Clicking each one works, but you can also ask for every circle in the drawing. `QSELECT` selects by kind, and the next command uses what it found:

```cad
QSELECT       Object kind (line, circle, text, …) <all>:
CIRCLE        …
Enter         5 found.
CHPROP        …
LA            Enter new layer name:
Holes         5 objects changed to layer "Holes".
Enter         Command:
Escape
```

The holes turn cyan. You did not colour them: they take the colour of the layer they are on, and if you change the layer's colour, all of them follow.

There is a way by mouse here too. Select the objects, and in the **Properties** panel click the value beside Layer and choose another.

## Draw on a layer

What you draw goes on the **current layer**. Make `Axes` current, and draw the two centre lines of the middle hole, a little longer than the hole itself:

```cad
LAYER         …
S             Enter name of layer to make current:
Axes          Current layer: "Axes"
Enter         Command:
LINE          Specify first point:
60,20         Specify next point or [Undo]:
60,60         Specify next point or [Undo]:
Enter         Command:
LINE          Specify first point:
40,40         Specify next point or [Undo]:
80,40         Specify next point or [Undo]:
Enter         Command:
```

They are red, but they look solid. The dashes are there and too small to see: the pattern was made for a much smaller drawing. `LTSCALE` enlarges every pattern in the drawing:

```cad
LTSCALE       Enter new linetype scale factor <1>:
10            Linetype scale: 10
```

![The plate with cyan holes and two red dashed centre lines across the middle one](../images/tutorial-layers-2.png)

For a drawing in millimetres, 10 is a good value to begin with.

## Hide, and protect

Switch a layer off and everything on it disappears from the screen. It is not erased, and comes back when you switch the layer on:

```cad
LAYER         …
OFF           Enter name(s) of layer(s) to switch off:
Holes         1 layer switched off.
ON            Enter name(s) of layer(s) to switch on:
Holes         1 layer switched on.
```

A **locked** layer stays in view, and you can still snap to it, but nothing on it can be changed. Lock the outline and try to erase it:

```cad
LOCK                            Enter name(s) of layer(s) to lock:
Outline                         1 layer locked.
Enter                           Command:
ERASE                           …
click the plate's edge (60,0)   1 was on a locked layer.
Escape                          Command:
```

Lock what is finished, and a stray click cannot spoil it. For the next chapters, unlock it:

```cad
LAYER         …
UNLOCK        Enter name(s) of layer(s) to unlock:
Outline       1 layer unlocked.
Enter         Command:
```

In the Layers panel these are the columns On, Freeze, and Lock. Freezing hides a layer as switching it off does. The column beside them, Plot, keeps a layer on the screen and off the paper, which suits guide lines and notes to yourself.

## See the line widths

Lineweights are for paper, so the screen does not show them at first. Click **LWT** on the status bar, at the very bottom, and the outline turns thicker. Click it again to go back. Printing uses the widths either way.

## If something went wrong

- **A new line has the wrong colour.** It went on the layer that was current. Select it and give it the right layer in the Properties panel.
- **Something you drew has vanished.** Its layer is off or frozen. Look for it in the Layers panel.
- **You cannot delete a layer.** Layer `0` always stays, and so does a layer that is current or has objects on it.

## What you can do now

You can sort a drawing into layers, give each a look, and hide or protect it. Most drawings you are sent will have dozens, and now you know how to find your way in them.

`LAYOFF` and `LAYISO` do the same by clicking an object instead of naming its layer; [all the layer commands](../commands.md#layers) are in the command reference. Leave the plate open. Next you give it dimensions.
