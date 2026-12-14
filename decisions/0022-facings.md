# ADR 0022: facings and view rotation in the preview

Status: accepted, 2026-12-14 (sprite display F1). The owner kept the
value rule, the Place gesture and the keyless View row proposed below, and
added axis pairs, on 2026-12-14.

A prototype often has art for several directions: a chair facing each
way, a door in each wall. The World can already store an object's
direction as a profile-declared object field, and the inspector and MCP
can set it, but the preview drew every object of a prototype with one
resource, and nothing in Place mode chose a direction. This ADR adds a
catalog member that maps a field's values to art, a way to choose the
facing when placing, and view rotation in quarter turns, so authors can
see behind walls and tall objects. Nothing changes in the World format
or the renderer.

## Owner decisions, 2026-12-13

1. **Storage:** a profile-declared object field that the catalog names.
   No World format change.
2. **Values:** any named list per prototype, each value mapped to a
   resource.
3. **In this pull request:** turning or choosing a facing in Place mode,
   facings shown on objects, and view rotation in 90° steps, each object
   choosing its art for its facing relative to the camera.
4. **Not in this pull request:** mirrored art (it needs a renderer
   release) and stamps turning facings ([ADR 0010](0010-catalog-stamps.md)
   decision 2 stays: stamps turn offsets, never art).
5. **Missing art for a facing:** draw the default resource and give a
   lint warning.

## The member

A catalog prototype entry may set `facing`, an optional member in both
formats, `tilewright.editor-preview/1` and `/2`, as the placement members
of [ADR 0021](0021-sprite-display.md) are: every format member is closed,
so an older editor refuses it ([ADR 0004](0004-project-art-in-the-preview.md)).

```jsonc
{"proto": "chair", "resource": "chair_s", "anchor": "standing",
 "facing": {"field": "facing",
            "resources": {"n": "chair_n", "e": "chair_e", "s": "chair_s", "w": "chair_w"},
            "order": ["n", "e", "s", "w"]}}
```

It is read strictly at load; each refusal names the prototype:

- `field`: a profile object field whose type is `string` with a non-empty
  `values` list. Any other field, or one the profile does not declare,
  refuses the catalog.
- `resources`: 1 to 64 values of the field, each mapped to a catalog
  resource id. Every resource is checked as the entry's own is
  ([ADR 0021](0021-sprite-display.md), the largest quad span), with the
  entry's anchor, pivot, scale and footprint, which every facing shares;
  the pivot's default, the bottom centre, is each art's own.
- `order`, optional: 2 to 64 distinct values of the field, listed
  clockwise: 4 or 8 values evenly spaced around a full turn, or 2 values forming an axis pair (90° apart); other counts never turn with the view. Values in `order` need not have art.
- No other member.

The entry's own `resource` stays the default art. The `catalog` report
lists the member, only on entries that set it: `facing` with `field`,
`resources` as a list of `{value, resource}` in byte order, and `order`
when given, so every other report is byte-identical.

## The value rule (implementing agent's proposal)

Value names alone do not say how a value turns, so the rule is the
`order` member's:

- **Turning.** Place mode's R steps to the next value of `order`,
  wrapping. Without `order` it steps through the mapped values in byte
  order.
- **View rotation.** Facings turn with the view only when `order` lists
  2, 4 or 8 values. With 4 or 8 a quarter turn of the view is exactly 1 or
  2 steps. With 2 the values are an axis pair (such as `ns` and `ew`, for
  art that looks the same from opposite sides), which swaps on every
  quarter turn (owner decision, 2026-12-14). Any other count, or no
  `order`, draws every object with its stored value's art in every view. A
  value that is not in `order` is drawn as stored too.
- **The shown value.** The view turns the World clockwise on screen
  (below), so an object whose stored value is `order[i]` is seen in a
  view turned `t` quarter turns as `order[(i + t · n / 4) mod n]`, with
  `n` 4 or 8, or `order[(i + t) mod 2]` for an axis pair, and draws that
  value's art. A chair facing `n` in a view turned 90° shows its `e` art.
- **What a placement may write.** Any value in `order` or mapped to art,
  as a field edit may write any of the field's values; R steps only
  through the values above. A facing chosen earlier that the member no
  longer offers (a catalog reloaded under the session) is replaced by the
  prototype's initial facing.
- **A lint warning for gaps.** `catalog.facing_unmapped` (a warning, the
  prototypes listed in its location) names prototypes whose `order` turns
  with the view while some value in it has no art: a turned view then
  draws their default art there.

The alternative was angles or compass names with a fixed meaning; the
owner chose project-named values, and `order` is the least the editor
needs to know about them.

## View rotation

- **View state only.** `ViewSpec::rotation` is 0 to 3 quarter turns
  clockwise; nothing is written to the World, its catalog or any file, and
  each session starts at 0. Only an isometric view turns: a top-down view
  with a turn is refused, and the desktop does not offer one.
- **No renderer change.** The isometric lattice is the same after a
  quarter turn of the plane, so turning the plane before the shared
  renderer projects it turns the view about the vertical. The preview
  turns every tile it gives the renderer: one quarter turn takes plane
  tile `[x, y]` to `[-y, x]` (`+x` goes to `+y`, a quarter turn clockwise
  on screen, the stamp R rule of ADR 0010), a footprint to the head tile
  and sides of the tiles it covers after the turn, the height field to the
  turned rectangle, and the camera's centre `[u, v]` to `[1 - v, u]`, so a
  tile's centre lands on its turned tile's centre
  (`crates/tilewright-editor-preview/src/turn.rs`). Projection, ground-first
  order, height bending and picking are then the renderer's own on the
  turned plane. Two things are not the same after a turn, and the preview
  corrects them (review fixes, 2026-12-14):
  - **The head tile.** A footprint's head is its minimum corner, which a
    turn makes another corner of the same tiles. The renderer lifts
    standing art by the height of the head it is given, so the preview
    adds the difference between the object's own head tile's height and
    the height of the plane tile under the turned head to its `z` (or the
    whole height when that tile is outside the height field): a
    multi-tile object stands at the same height in every turn.
  - **Culling.** An object is kept when its turned head lies in the
    turned scan; the chunks looked up reach the largest footprint side,
    less one tile, further than the turned scan, since the plane head may
    lie that far from the turned one. Before this fix a turned view could
    drop a long footprint that met the view.
- **What rotates.** Terrain cells, placed objects and their footprints,
  heights (the renderer bends ground from the turned field), the cell
  reference grid every tool aims at, the result preview's ghosts, culling
  (worked out in the turned plane, where the art's screen rectangle and
  the scan's sides are, then turned back to find the chunks), the height
  tint's slope and fall strips (plane sides `-y`, `+x`, `+y`, `-x`
  clockwise; side `s` is drawn on edge `(s + t) mod 4`) and the facings of
  objects whose `order` turns with the view. Anchor and portal badges keep
  their screen corners: they follow the screen, not the plane.
- **What stays.** Every input and output in plane tiles: `ViewSpec::bounds`,
  the camera's centre, the view window, the edit area, selection keys,
  picks, every action, every tool's cells and stamps' recorded offsets.
  Each art image is drawn as it is: ground art is not redrawn for the new
  side, and footprints do not follow an object's facing (that would need
  footprints that depend on fields; out of scope).
- **The desktop.** The View row, "View: turned 0°", sits right after the
  Layers row with the other view toggles, in every mode, in isometric
  worlds only; each click turns the view a quarter turn clockwise, and the
  fourth turns it back. No key: every free letter is taken. The status
  line says the new turn. A turn draws the view again as a resize does, so
  an open draft, a portal step or a road being drawn stays. WASD pans and
  Move mode's nudges move by screen direction, as unturned: the step is
  turned back to the plane. M flips the shown stamp left to right on
  screen in a turned view too: in a view turned an odd number of quarter
  turns the screen's vertical is the plane's other diagonal, so M is
  `[dx, dy] → [-dy, -dx]` there (`StampView::IsometricTurned`); R still
  turns clockwise on screen.
- **CLI and MCP.** `render --rotation DEGREES` and the MCP `render` tool's
  `rotation` take 0, 90, 180 or 270; a turned top-down view is refused
  with `target.unknown`. The report gives `image.rotation` in degrees only
  on a turned view, so other reports are byte-identical. `lint` checks the
  unturned view the desktop opens.

## Default art and its warning

An object of a prototype with a `facing` member draws the entry's own
`resource` when it has no string value in the field, or the value shown
has no art. The view gives one `preview.facing-default` diagnostic with
the count, numbers only: "2 placed objects have no art for their facing as
shown; the preview draws their prototype's default art." `lint` reports it
as a warning for the desktop's default view, as it does
`preview.placeholder-art`. Prototypes without the member are never
counted. Missing art in a turned view (a rotation that lands on a value
without art) counts the same way in that view.

## The Place gesture (implementing agent's choice)

- With a prototype that has a `facing` member chosen in Place mode (no
  stamp, copy or Erase objects), R turns the next placement's facing one
  step clockwise, and a "Facing: e  R" button under the placing row does
  the same. This extends ADR 0010's rule that R acts on what Place mode
  puts down: R is Reopen everywhere else, and stays Reopen in a blocked
  session. The facing starts at the grant's default for the field when
  the member offers it, else the member's first value; choosing the same
  prototype again keeps it.
- The status line says it: "Ready. Click a tile to place chair facing e
  (R turns it)." In a turned view the row also says how the view shows it:
  "Facing: n (seen as e)  R".
- The chosen value is the stored value, the same in every view.
- **One step.** `Action::Place` gains an optional `facing`: the session
  checks that the prototype's member offers the value (`input.invalid`
  otherwise) and writes the field in the same `object.insert`, in place
  of any grant default for it, so one Undo takes the object back. The
  sandbox's Action JSON writes `facing` only when given, so every other
  recorded step is byte-identical, and the MCP editing server's `place`
  takes it too.
- **Turning a placed object** is the existing field edit (`SetField`),
  where the grant lists the field: no new action.

## Not decided here

Mirrored art, stamps turning facings, a facing arrow over selected
objects, a drag-to-face gizmo, footprints that follow facings,
rule-based auto-facing, top-down view rotation, and a key for turning the
view. Animation per facing is [ADR 0023](0023-animation.md).
