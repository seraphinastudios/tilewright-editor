# ADR 0024: picking within a stack

Status: accepted, 2026-12-24 (sprite display S1). The owner chose the list,
the stepping and the outline below on 2026-12-24; the coordinator's
defaults and the implementing agent's choices are marked as such.

A click in the preview selected whatever is in front at the pixel, and
nothing else there could be reached: an object behind a tall sprite, or at
the bottom of a pile on one tile, could be selected only by hiding a layer
or moving its cover away. Nor did the map show where a covered selection
is. This ADR adds the list of what a click covers, two ways to walk down
it, an outline of the selection drawn over its cover, and the same question
for the CLI and MCP. It is read-only: nothing changes in the World format,
in what a first click selects, or in what is drawn of the World.

## Owner decisions, 2026-12-24

1. **The list** shows everything drawn under the clicked pixel, front to
   back, art that reaches there from other tiles included.
2. **Reaching a covered object:** choose it in the sidebar's list, or click
   the same spot again to step down one. Repeated clicks step in Select
   mode only.
3. **A covered selection's outline** is drawn over whatever covers it. The
   art is unchanged and nothing fades.

Coordinator defaults (reversible): stepping wraps from the last entry to
the first, and starts at the front again when the pointer, the view, the
clock's frame or the World changes in a way that changes the stack; objects
and terrain of hidden layers are not in it; the list is capped and says how
many more there are.

## The query (implementing agent's form)

`PreparedPreview::stack(generation, x, y, maximum)` in the preview crate
answers from a prepared frame: the selection keys drawn at the pixel, front
to back, at most `maximum`, and how many there are in all. It walks the
frame's quads from the last drawn to the first, skips those whose pixel
bounds miss the pixel, and asks the shared renderer's own functions
(`for_each_quad_pixel`, `sample_quad_rgba8`, `shade_quad_rgba8`) whether the
rest cover it.

- **Coverage** is the reference pick mask's: a pickable quad covers a pixel
  when its shaded alpha there is not 0. A transparent pixel of a sprite is
  therefore not on that sprite. The first entry is always what a click
  selects (`pick`).
- **Order** is the scene's own draw order. The editor sorts nothing, so the
  list cannot disagree with the picture. Among objects of one tile that is
  the render layer, then the sub-layer, then the place in the chunk's
  object list, the later in front. `z` takes no part: it lifts the art on
  the screen and never brings it forward.
- **Each selection appears once**, where its front quad is.
- **Ground cells are entries** like any other, normally the last. A click
  on bare ground so selects the cell it always selected, and stepping past
  the lowest object reaches the ground under it.
- **Animation, turned views, placeholders, multi-tile footprints** and tall
  art need no rule: the query reads the frame that is shown.

An oracle test compares it with frames the shared reference renderer
draws: at every pixel of its frames the first entry with
the mask, and at every third pixel the whole stack with each selection
rendered alone, top-down, isometric at four turns, at two clocks and off
the art grid.

### Cost

Measured in a release build on the CPU, 1280 × 800, medians (worst):

| View | Quads | Under the pixel | Stack | Pick by mask |
|---|---|---|---|---|
| A pile on one tile | 2,024 | 1,002 | 0.21 ms (0.24) | 39 ms (41) |
| A full view | 4,096 | 20 | 0.16 ms (0.20) | 129 ms (133) |

The other method considered, drawing the mask again without each entry
found, would cost the last column once per entry. A Select or Move click now
asks the stack instead of the mask, so it is faster than before. The
query runs on a click, and once when an edit, an undo or a layer toggle
prepares a new scene while a list is shown; nothing runs on hover.
Repeat the measurement with
`cargo test --release -p tilewright-editor-preview --test stack -- --ignored --nocapture`.

## The list (implementing agent's layout)

After a click in Select or Move mode on a spot with more than one entry,
the sidebar's first rows are "Under the click: 2 of 5" and a row for each
entry: its picture, its prototype (or the terrain), and its tile, render
layer and sub-layer. The selected one is marked, and a click on a row
selects it. Two to six rows show, by the window's height, about two fifths
of the sidebar at most, so the inspector and the tools stay reachable at
1280 × 800; the wheel scrolls the rest. At most 64 entries are listed, and
the line under the rows counts the others.

**Never stale.** The list belongs to one World and one view. A saved edit,
an undo or redo, and a layer shown or hidden work it out again at its
pixel; a pan, zoom, turn or resize drops it, as does a click in another
mode. A row can therefore only name something that is there, and the
session checks the key again as it does for any selection. While an
animation plays the list stays as it was clicked, since rows that move
under the pointer cannot be clicked; the next click reads the frame then
shown.

## Stepping (implementing agent's definition of "same spot")

A click is on the same spot when it lies within 4 logical pixels, on each
axis, of the first click of the run, and the stack at its own pixel equals
the listed one. The first click of the run, not the last, is the anchor, so
a run cannot drift. The step goes from the selection, so a row chosen in
the list and then a click continues from that row. After the last entry
comes the first. Anything that changes the stack ends the run: the next
click selects the front.

Because the stack is compared at the clicked pixel, a click a pixel aside,
off the edge of a thin sprite, starts again at the front rather than step
through a list that is not that pixel's.

Move mode lists, since its click selects too, but never steps: a second
click there is the start of a move. A run also begins in Select mode only,
with a click or a chosen row, so the first Select click after one in Move
mode selects the front. In stacks deeper than 64 stepping wraps after the
64th.

## The outline (implementing agent's drawing)

The outline is drawn over the whole World, under the badges and the
interface: two logical pixels of amber with one dark one outside it, around
the pixels the selection's own art covers. A logical pixel is the nearest
whole number of physical ones, at least one. It has the coverage rule above,
so it follows the art's shape, not its rectangle. It is drawn for every
selected object, covered or not and in every mode, because "covered" is a
matter of degree and an outline that comes and goes as things move reads as
a fault; before this the map did not show the selection at all. A selected
ground cell is outlined in Select mode only: terrain and height tools show
their own marks there.

It is a picture the editor makes from the shared renderer's coverage and
hands to the shared renderer as an ordinary overlay quad: no World pixel is
changed and no projection or painter is added. Gaps in the art narrower
than the rings, as between the bars of a fence, stay clear rather than fill
with amber: the rings are drawn only outside the art grown by their width
and shrunk again. That is worked out past the viewport's edges too, so for
the art in the view the rule is the same beside them. A narrow gap whose far
side is just outside the view still gets a ring, because the silhouette
holds only the art in the view.

It is worked out for the viewport of the scene that is shown, which a
refused resize leaves smaller or larger than the window. In a frame at the
scene limits it is the first thing left out, alone: the zones, badges and
marks stay, and the status line says nothing. Only a frame still too full
then gives up overlays as before.

**Cost.** It is worked out again only when what is drawn of the selection
changes, which is also each step of the selection's animation, each pan and
each zoom. The silhouette, which pixels the art covers, and the rings round
it cost about the same, by the size of the art on the screen:

| Art on the screen | Silhouette | Rings | Together |
|---|---|---|---|
| 300 x 300 | 1.0 to 1.5 ms | 0.8 to 1.0 ms | 1.7 to 2.5 ms |
| 1200 x 700 | 9 to 10 ms | 7 ms | 16 to 18 ms |
| 2500 x 1400 | 34 to 36 ms | 41 to 46 ms | 81 to 83 ms |
| 3800 x 2100 | 74 to 77 ms | 80 to 92 ms | 154 to 166 ms |

These are the medians of 15 rounds in each of two runs of
`outline_benchmark`, in a release build on one desktop's CPU, for one crate
stretched to that size. Art of ordinary size takes far less: 0.02 to 0.04 ms
for the silhouette in the views above.

A selection that fills a large screen is therefore felt while it animates
or the view moves. Nothing more is done about it here.

## The CLI and MCP query

`stack --pixel X Y` and the MCP `stack` tool return
`tilewright.editor-stack/1`: the entries, front to back, at a pixel of the
image `render` draws with the same `region`, `scale`, hidden layers,
`rotation` and `clock`.

**Why a pixel and not a tile.** The question is about the picture: what
covers what depends on the art's shape, its anchor, the turn and the frame,
and `tile` already lists what stands on a tile. "Everything drawn at tile
X, Y" would need a rule for which of the tile's pixels count, and would
either leave out art from other tiles or list neighbours that touch a
corner. An agent that works from a `render` image has a pixel, and reuses
the arguments that made the image; the frame, its pixel bounds and its
refusals are the same code (only the MCP `render`'s cap on the PNG's bytes
has no meaning here). Pixels of the project-art mark are not part of the
view and are refused.

A report lists at most 64 entries and counts the rest (`stack_more`). It is
one bounded list of short entries, so the MCP tool does not page it.

## Out of scope

Fading or hiding covers; stepping in other modes; Alt+click; box or
multiple selection; stamps; lighting; a renderer or World change.

## Draw-order editing (next pull request)

The owner has also chosen that the order and the sub-layer of objects on
one tile become editable; between tiles, the nearer one stays in front. It
follows in its own pull request, which fills in this section. The list
above is where it is meant to live. Its entries carry the render layer and
the sub-layer; the last of what decides the order, the place in the chunk's
object list, is the list's own order among entries equal in both.
