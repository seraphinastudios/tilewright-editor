# ADR 0016: matching by terrain rather than by raw value

Status: accepted, 2026-12-06 (issue #58, terrain tools pull request 3 of 12).

World's terrain transitions (World FORMAT.md, section 13) let a terrain
hold several prototypes: a brush that paints the terrain writes the first,
and the others, such as a hand-placed variant, count as the terrain where
they are painted. The editor's terrain tools did not know this. They
compared raw values, so:

- **the brush erased variants**: a stroke of `grass` over `grass_flowers`
  overwrote the variant, because a cell is left out only when it already
  holds the stroke's exact value;
- **fill and replace stopped at variants**: they matched the start cell's
  exact value, so a fill of a grass field with hand-placed variants left
  holes, and a replace missed the variants.

This pull request adds the engine half of the fix: an optional member on
the two kinds, its wire form and its MCP schema entry. The desktop toggle
is pull request 5, and the preview of the edges a stroke will create is
pull request 7.

## Owner decisions, 2026-12-05

1. **An optional `by_terrain` member on `paint_stroke` and `fill_terrain`**
   (which covers replace), chosen over new kinds and over terrain-level
   grants with new kinds. Without the member each kind means exactly what
   it meant before.
2. **The default: on in the desktop** whenever the grid is the terrain
   layer, with a key to toggle it; **opt-in over MCP**, where an action
   without the member matches raw values. This mirrors Keep walkable
   ([ADR 0012](0012-keep-walkable.md)). The desktop default is decided
   now and lands with the toggle in pull request 5; until then the desktop
   records no `by_terrain`.
3. **Hand overrides survive a repaint.** Repainting a terrain does not
   clear hand-placed tiles on the grids transitions draw into: World's
   resolver lets a source tile win. Removing one is an erase on that grid
   ([ADR 0014](0014-erase.md)).

## The rule (frozen for both kinds)

A value's **terrain** is the terrain of the profile's transitions whose
`protos` hold it; the loader lets a prototype be in at most one terrain.
The empty value, and a value no terrain holds (a *stray* prototype), have
no terrain.

- **Brush (`paint_stroke`).** When the stroke's `proto` is a terrain's
  first prototype, the covered cells whose value is already of that
  terrain are left out, so their variants survive. Cells already holding
  `proto` are left out as before, and every other cell, a stray prototype
  included, is painted.
- **The variant-row rule.** When `proto` is a variant (a terrain's
  prototype other than its first) or a value in no terrain,
  `by_terrain` changes nothing for that stroke: the stroke is planned
  exactly as without it. Picking a variant row in the palette therefore
  still places that variant on cells of its own terrain, and the desktop
  needs no toggle for it.
- **Fill and replace (`fill_terrain`).** When the start cell's value has
  terrain `T`, the region matches every cell whose value has terrain `T`,
  variants included: with `contiguous`, the cells joined to the start
  cell through edge neighbours within the view; without, every such cell
  of the view. When the start cell has no terrain (it is empty, or of a
  chunk that does not exist) or holds a stray prototype, the region
  matches the start cell's raw value exactly as without the member. The
  region then goes through the stroke planner, which leaves out cells
  already holding `proto`, and **the brush's rule applies to it too**:
  when `proto` is a terrain's first prototype, the region's cells already
  of that terrain are left out, so their variants survive. A fill of
  another terrain's region with `T`'s first prototype covers that
  region's variants, which is what closes the holes; a fill of `T`'s own
  region with `T`'s first prototype changes nothing and is refused with
  change.none, saying that every cell already holds that terrain. With a
  variant or a value in no terrain nothing is left out beyond cells
  already holding `proto`, as for the brush.
- **Stray prototypes are matched by raw value.** A stray prototype is not
  part of any terrain: the brush paints over it, a fill by terrain of the
  terrain around it stops at it, and a fill started on it matches cells
  holding that same prototype.

## With an erase (`proto: null`, ADR 0014)

- **Brush.** An erase is neither a first prototype nor a variant, so no
  skip rule applies: a brush erase with `by_terrain` erases exactly what it
  erases without the member, variants included, and is the same
  transaction byte for byte.
- **Fill and replace.** The region is matched by terrain as above, so a
  fill or replace erase with `by_terrain` erases the whole terrain region,
  variants included. From a start cell with no terrain it still changes
  nothing (change.none), as an erase from an empty start cell always has.

Everything else about an erase is ADR 0014's: its grant, the cells left
out, the notes and the chunks World deletes.

The skip rule for fill and replace was the coordinator's decision of
2026-12-06, after the first draft of this pull request rewrote `T`'s
variants to `T`'s first prototype when filling `T`'s own region: the
brush and the fill now treat a terrain alike. The owner was told and can
reverse it.

## Refusals

- `by_terrain` is refused with **input.invalid** when the World profile has
  no transitions, or when the action's grid is not the transitions'
  terrain layer (another ground grid, or a grid the profile does not
  have). Matching by terrain means nothing there, and refusing says so
  rather than silently matching raw values. This mirrors `walkable`, which
  is refused without `movement`.
- A stroke checks it after the stroke rule (its cells) and before the
  grant and the view; a fill checks it first, before its start cell. No
  refusal code is new.

## Scatter roads and `draw_road`

A road painted with a terrain finishes as a `paint_stroke`, so once the
desktop sets the member (pull request 5) a terrain road can carry it. A
road painted with a scatter palette finishes as a `scatter_terrain`,
which does not take `by_terrain`: a scatter writes a drawn value per cell,
and the member is refused on it with action.invalid like any member the
kind does not have. Whether `draw_road` (pull request 10) passes the
member through to the terrain it paints is decided there: it does, cell
by cell ([ADR 0019](0019-draw-road.md), decision 7).

## Versioning (ADR 0004)

ADR 0004's rule is that an optional member may be added within a format
version, because every member is closed and a reader that does not know
one refuses it rather than ignoring it. The Action JSON form follows it:

- `by_terrain` is written only as `true`. A step without it is the step
  recorded before the member existed, byte for byte, and means what it
  meant then. `"by_terrain": false` is refused in the Action JSON form
  (each kind has one form), and the MCP server drops a `false` before
  decoding, so a client may send it.
- An editor from before this member refuses an action holding it with
  action.invalid, as it does any unknown member, rather than replay it by
  raw value.
- The rule above is part of what a recorded step with `by_terrain` means;
  a different rule needs a new member or kind.

The rule reads the transitions document, which is part of the World. A
recorded step prepared after the document changed may match other cells;
it then prepares another transaction and is reported as diverged, or its
per-cell `expect` refuses it, as for any step prepared against a changed
World. No new mechanism is needed.

## Implementation decisions (this pull request, not the owner's)

These were chosen by the implementing agent; the owner can revisit any of
them.

- **`fill::region` keeps its meaning.** The public function still matches
  raw values; the engine calls a crate-private variant that takes the
  transitions. The matching is one comparison per cell, so the region's
  bounds and its cost are unchanged.
- **The brush stroke carries the flag.** `Stroke` gains `by_terrain`,
  fixed at the press like `walkable`, so `Session::stroke_changes` and
  the dispatch of the stroke's action plan with the same code; the
  desktop sets it in pull request 5. `Session::fill_changes` reads it from
  the `FillTerrain` action.
- **The member is a plain `bool` on the action**, `false` by default in
  every desktop gesture for now, as `walkable` was before its toggle.
- **The MCP schema** gives each of the two kinds an optional boolean
  `by_terrain` (default `false`), so the kinds stay 22.

## Not decided here

The desktop toggle and its key (pull request 5); the preview of the edges
a stroke will create (pull request 7); a scatter over a fill or replace
region. Whether `draw_road` passes the member through (pull request 10)
has since been decided in [ADR 0019](0019-draw-road.md), decision 7: it
does.
