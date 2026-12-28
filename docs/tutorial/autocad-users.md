# CadSlate2D for AutoCAD users

You can work here now. [Open the editor](https://cadslate2d.com/), type `L`, and draw. This page saves you the surprises: what carries over, which habits do not, what is missing and what to use for it, and what you will find here that AutoCAD does not have.

## What is the same

- **The command line.** Type anywhere, with no need to click it first. Space or Enter accepts, and at an empty prompt repeats the last command. Esc cancels, and the up arrow brings back what you typed.
- **The aliases.** `L`, `PL`, `C`, `REC`, `M`, `CO`, `RO`, `MI`, `O`, `TR`, `EX`, `F`, `CHA`, `S`, `AR`, `X`, `H`, `MT`, `DLI`, `LA`, `MA`, `B`, `I`, `Z`, and most of the rest.
- **The answers.** `100,200`, `@50,0`, `@50<45`, a distance typed while you point, and an option by its capital letter.
- **Selecting.** Before the command or after it. A box to the right takes what is inside it, a box to the left what it touches. At `Select objects`, Fence, WPolygon, CPolygon, Previous, Last, and ALL work by the letters you know.
- **The keys.** F3 object snaps, F7 grid, F8 ORTHO, F9 snap, F10 POLAR, F11 tracking. The wheel zooms, dragging it pans, and a double-click on it shows the whole drawing.
- **The menus**, which are those of the 2007 and 2008 classic workspace. There is no ribbon.
- **Grips, layers, blocks with attributes, dimension styles, layouts with viewports, and `ByLayer`**, as you know them.

## Habits to change

| You are used to | Here |
| --- | --- |
| Dialogs for layers, hatches, dimension styles, and plotting | The command line asks instead, as `-LAYER` or `-HATCH` would. Layers and properties also have panels on the right |
| `END`, `MID`, or Shift and right-click for one snap | The snaps that are switched on do it: point near the place and read the marker. `OSNAP` switches on Nearest, Perpendicular, and Tangent, which are off at first |
| `FROM`, to start at a distance from a point | Tracking (F11): rest on the point, move away from it, and type the distance |
| `'ZOOM` in the middle of a command | Use the wheel, which works at any prompt |
| Feet and inches as `1'6"` | A number with its unit: `18in` or `1.5ft`, converted to the drawing's own. The drawing must have one: see `UNITS` |
| Enter at the first prompt of `LINE` to go on from the last point | Snap to that point |
| `TRIM` that cuts at once | The older way: choose the edges first, or press Enter for all of them, then pick what to remove |
| Input boxes beside the pointer | The command line asks, and the status bar shows where the pointer is |
| Dimensions and hatches that follow their object | They do not, unless you move them with it. `STRETCH` over both keeps a dimension right. For a dimension that *drives* the shape, use `DIMCONSTRAINT` |

**Bring your aliases.** `ALIASEDIT` takes lines written as in `acad.pgp`. Two that your fingers may ask for, since they are not built in:

```text
MO, *PROPERTIES
PR, *PROPERTIES
```

A line that names a command this program does not have is refused by its number, and the others are kept.

## What is not here

| In AutoCAD | Here |
| --- | --- |
| `3DORBIT`, `EXTRUDE`, and the rest of 3D | Nothing. This is a 2D program, and means to stay one |
| `UCS` | One coordinate system. `ALIGN` turns the drawing instead |
| `XREF`, `XATTACH`, `XCLIP` | `INSERT` and then `~` places another drawing as a block. It does not follow the file when that changes. A drawing you open that has external references opens without them, and names each one it could not show |
| `BEDIT`, `REFEDIT` | `EXPLODE` one copy, change it, and make the `BLOCK` again under the same name |
| Dynamic blocks | [Ready-made parts](constraints.md#ready-made-parts) and constraints, for shapes that come in sizes |
| `TABLE`, `FIELD` | `BOMTABLE` for a parts list, `NOTES` for a block of notes |
| `TOLERANCE` | Nothing for geometric tolerances |
| `MLINE` | `WALLS`, or `PEDIT` and its `Width` for a thick line |
| `REGION`, `MASSPROP` | `BOUNDARY`, and `AREA` with its `Object` option |
| `GRADIENT`, and colours beyond the 255 | A solid `HATCH` in the nearest colour |
| `QLEADER` | `LEADER`, or `MLEADER` |
| `DIMARC`, `DIMJOGGED`, `DIMBREAK`, `DIMSPACE` | Nothing |
| `FILTER`, `SELECTSIMILAR` | `QSELECT` |
| `OOPS` | `UNDO`, or Ctrl+Z |
| `VPORTS`, `VPCLIP` | `MVIEW`, for rectangular viewports on a layout |
| `PAGESETUP`, `PUBLISH`, and plot style tables | `PLOT`, one sheet at a time, in colour or black. Each layout remembers its own settings |
| `OPTIONS`, `SETVAR` | `SETTINGS`, and a command for each thing that has one: `LTSCALE`, `PTYPE`, `DIMSTYLE` |
| `REGEN`, `REDRAW` | Never needed |
| `SCRIPT`, `APPLOAD`, and LISP | Nothing. There are no add-ons |

## What is new here

| What | Where to read |
| --- | --- |
| **Describe a drawing and have it drafted**: a part, a floor plan, or a sheet with its views and parts list. You see it on the canvas before you accept it, and one undo removes it. Optional, and needs an account | [Drawing with the AI](ai.md) |
| **Parts by numbers.** `PLATE`, `SLOT`, `HOLEPATTERN`, `BOLTCIRCLE`, and `FLANGE` ask for sizes and draw the part with its constraints already on it. Change one number later, and the part follows | [Ready-made parts](constraints.md#ready-made-parts) |
| **A sheet in two commands.** `TITLEBLOCK` draws the border at your scale, and `SHEETLAYOUT` makes the layout for it, with its viewport at exactly that scale | [Printing to PDF](plotting.md) |
| **Views, parts lists, and balloons.** `PARTVIEWS` draws a part's standard views in projection; `BOMTABLE` and `BALLOON` keep their numbers the same | [The command reference](../commands.md) |
| **Plans from a list of rooms.** `FLOORPLAN` lays out the rooms you name with the areas you give; `ELEVATION` and `BSECTION` draw its façades and sections | [A brief for a floor plan](ai.md#give-a-brief-for-a-floor-plan) |
| **Small ones worth knowing.** `TANARC` puts an arc between two objects without trimming them, `ARRAYGRID` fills an outline with copies, and `MEMBERS` turns centre lines into members with a width | [The command reference](../commands.md) |

It is also free, runs in any current browser, and needs neither an installation nor a licence server.

## Your files

- **DWG opens from AutoCAD 2000 to 2008**, and saves as 2000, 2004, or 2007. A DWG from AutoCAD 2010 or later does not open yet. In AutoCAD, use Save As and choose *AutoCAD 2007 Drawing*, or save a DXF.
- **DXF opens from any release**, if it is ASCII, and saves as release 2000.
- **A report names what was left out**, such as 3D solids or a gradient. Read it, and keep the original: saving here writes only what is here.
- **Text looks different.** Every font is drawn with one plain stroke font, so a line of text may come out longer or shorter than you know it. The words, heights, and positions are kept.
- **Constraints made in AutoCAD are not read.** Their geometry is.
- **The DWG files saved here** are read back by an independent program in our tests, but we have not yet tried them in AutoCAD itself. Look over the first one you send. If something is wrong with it, [tell us](https://github.com/cadslate2d/cadslate2d/issues).

The full account is in [DWG and DXF files](../dwg-editor.md).

## Where to go next

- [What CadSlate2D does](../features.md) lists every command by what it is for.
- [The command reference](../commands.md) has the options of each.
- [Constraints and parts](constraints.md) and [Drawing with the AI](ai.md) are the two chapters most worth your time. You can skip the first three.
