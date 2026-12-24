# Drawing with the AI

Tell the assistant what you want in plain words, and it drafts it: a hole, a part, a floor plan, or a whole sheet with its title block. What it makes is ordinary geometry that you can change like anything else. This chapter shows what to write so that it comes out right.

The assistant is optional, and everything else works without it. To use it, sign in with your email in the AI panel, on the right of the editor. Each **Try it** below opens the editor with the request written in the panel. Nothing is sent until you press Ask.

## Say what, how big, and where

Give the numbers: sizes, positions, how many, and the unit if it is not the drawing's. If you leave something open, the assistant draws it the simplest way, and its reply says what it assumed.

```ask
Draw a circle of radius 25 centred at 100,100
A 120 by 80 rectangle with its lower left corner at the origin, and a hole of diameter 10 at each corner, 10 in from both edges
Six holes of diameter 8 evenly spaced on a circle of radius 50 around the origin, the first at 50,0
```

If positions such as `100,100` mean nothing to you yet, [the first chapter](first-drawing.md) explains them in two minutes.

## Look before you accept

The answer is a **proposal**. It is drawn in its own colour, with its steps listed in the panel, and your drawing has not changed yet.

- **Accept** puts it in the drawing as one step, so one undo takes it all back.
- **Reject** leaves no trace.
- **Revise** keeps it while you say what to change: *make it radius 40 instead*.

If an answer is close, revise it. That works better than starting over.

## Talk about what is selected

Select objects first, then say what to do with them. The panel shows you exactly what would be sent, the selected objects and your layers' names, and asks each time. Without your yes, none of your drawing leaves the browser.

```ask
Move these 25 mm up
Fillet these two lines with a radius of 10
Put these on the Walls layer
```

These need something selected, so draw it first and type the request in that same tab.

## Ask for parts that stay consistent

Plates, slots, hole patterns, and flanges come out with their rules attached: the holes stay 10 mm from the edges, the slot keeps its width. Change one dimension later, and the rest follows. If you are choosing between shapes, ask for options.

```ask
A round flange centred at 0,0: 150 outside, a 50 bore, and eight Ø12 holes on a 110 pitch circle
Draw a horizontal slot 10 mm wide with its centres 40 mm apart, centred at 100,50
Show me three options for a 120 × 80 mm plate with its lower left corner at the origin and four Ø8 holes 10 mm in from the corners: square corners, corners rounded to 10 mm, or 10 mm chamfers
```

If you only want the flange as a file to cut, the [flange page](https://cadslate2d.com/flange-dxf-generator/) makes one with no account.

## Give a brief for a floor plan

Say how big the plot is, which rooms you want with their areas, and which must connect. The program lays out the plan and draws its walls, doors, and labels. Then change it in words, or ask for its elevations and sections.

```ask
A floor plan on a 10 × 25 m plot: 3 bedrooms, one of them a suite with its own bathroom, a kitchen connected to the living room, about 120 m² in all
A small office on a 15 × 15 m plot: a 15 m² reception, four 10 m² offices, an 18 m² meeting room, and a 3 m² WC
```

## Ask for a whole sheet

Name the paper, the scale, the projection, and the views. List the parts for a bill of materials, and say what to dimension. The program lines up the views, marks the sections, numbers the parts, and checks the result before you see it.

```ask
Draw a drawing sheet for an L-bracket on an A4 sheet at 1:1 in third-angle projection, with front, left side and top views. The bracket is 80 mm wide, 60 mm high and 40 mm deep, of 5 mm plate. Dimension the width, height and depth. Add a bill of materials — part 1, Bracket, 1 off, steel S235 — and balloon it.
Draw the standard views of a block 100 wide, 50 high and 40 deep with a 10 mm hole right through it from the front at x 60, z 25, in first-angle projection, its front view's lower left corner at the origin
```

If you have a full specification, give all of it. The assistant keeps the paper and the scales you name, and tells you what does not fit instead of quietly changing it.

## If the answer is not what you meant

- **A size or a place is wrong.** Look at the steps in the panel for what it took your words to mean, then revise with the number.
- **It assumed something.** Its reply says what. Next time, say what is fixed and what it may choose.
- **It says it cannot.** It does not do 3D, rendering, printing, or files, and says so.

Use the words a drawing uses, such as layer, view, and `1:50`, in any language you like. Then check what it made as you would check a colleague's drawing: `DIST` measures between two points, and a click on an object shows its sizes in the Properties panel.

How it works, and what is sent where, is on [the assistant's own page](../ai-assistant.md).
