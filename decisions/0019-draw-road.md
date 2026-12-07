# ADR 0019: styled roads as one `draw_road` step

Status: accepted, 2026-12-06 (issue #58, terrain tools pull request 10 of
12).

A river took three gestures: a road painted with a water value, a second,
wider road for a bank, and a separate grade step. Each was its own undo
step, so a refused later part left the earlier ones saved, and agents had
no way to ask for a river at all. This pull request adds the engine half
of styled roads: a catalog member that names road styles, a new kind that
draws one along recorded points as one transaction, its wire form and its
MCP schema entry. The desktop's style picker is pull request 11, and wall
pieces are pull request 12.

## Owner decisions, 2026-12-05

1. **One intent kind, `draw_road`.** A styled road is one transaction and
   one undo step. This deliberately reverses owner decision 1 of
   2026-11-23, that "a road is a drawing gesture that produces existing
   edits", with no new recorded kind. The reason it changed: a styled road
   has several parts (centre, bank, heights, later walls), and as a
   gesture of existing edits each part is its own step, so a refused later
   part leaves a river without its carve, and an agent, which sends
   intents rather than gestures, gets no styles. One kind makes the whole
   road one step and one intent. Roads drawn without a style stay gestures
   of existing edits, and "Grade road" stays for them.
2. **Styles live in the catalog** as `editing.road_styles`, next to the
   grants that limit them, and a step records a style **by name**, as a
   scatter step records its palette ([ADR 0005](0005-catalog-palettes.md)).
   It is resolved when the action is prepared. ADR 0009 chose "copied, not
   named" for stamps because a stamp's members are its whole meaning and
   are small; a style is a bundle of rules over values the catalog already
   names and grants (palettes, the height range), so it follows the
   palette's precedent: a style changed in the catalog changes what a
   recorded step prepares, exactly as a palette does, and no recorded step
   carries a copy of catalog data.
3. **Recorded points.** A road records its points, and the engine reuses
   [ADR 0015](0015-ramp.md)'s frozen corridor. It refuses with
   input.budget rather than truncating.
4. **Keep walkable for the grade** is the exact shape plus ADR 0015's slope
   check, which refuses and never clamps. Side walls are exempt.
5. **A carve only lowers.** It follows the grade and never raises a cell. A
   carve target outside the granted range is refused, not clamped. (The
   carve's target is now the recorded bed; see decision 8.)
6. **Continuable.** Heights are recorded per point, not sampled at the
   first point, so a road continued into the next window joins without a
   step. The desktop fills them from the committed World (pull request
   11); over MCP they are explicit.
7. **`by_terrain`** ([ADR 0016](0016-by-terrain.md)) reaches `draw_road`
   painting, so a styled road keeps a cell's existing variant of the
   terrain it paints.

## Owner decision, 2026-12-06: record the bed

8. **For a carve style, `heights` are the riverbed itself**, not the
   surface it is cut from. The first version carved to the grade less the
   style's depth, so a carve continued in the same view, which reads its
   first height at the joint, read the carved bed and carved another depth
   below it: a step down by the depth at every joint. Recording the bed
   makes a continued carve join exactly, as a continued grade does. The
   bed is graded along the points with the grade's own rule; each centre
   cell becomes `min(height, bed)`, so a carve still never raises a cell,
   and the recorded heights are checked against the range directly (there
   is no derived target). The style's `{"carve": depth}` stays, with the
   same bounds: it now tells a client (the desktop, pull request 11) how
   far below the sampled ground to put a new bed, and tells the engine
   only that the style carves (lowers only) rather than grades.

## The catalog member

`editing.road_styles` is an optional member of `preview.jsonc`, the same in
catalog formats 1 and 2 (ADR 0004's rule for optional members: every
member is closed, so an editor from before it refuses a catalog that has
it, and a catalog without it loads exactly as before):

```json
"road_styles": [
  {"name": "river", "grid": "floor", "center": {"value": "water"}, "radius": 1,
   "bank": {"palette": "shore", "width": 2}, "heights": {"carve": 3}},
  {"name": "cobble_road", "grid": "floor", "center": {"value": "cobble"},
   "radius": 1, "heights": "grade"}
]
```

- `name`: a World identifier of at most 64 bytes, unique. At most 32
  styles.
- `grid`: a ground grid with an `editing.terrain` grant.
- `center`: `{"value": v}`, a value granted on `grid`, or
  `{"palette": p}`, an `editing.palettes` entry on `grid`. Exactly one.
- `radius`: the default centre radius, an integer from 0 to 8.
- `bank` (optional): `{"value": v, "width": w}` or `{"palette": p,
  "width": w}`, with `w` from 1 to 4.
- `heights` (optional): `"none"` (as when it is left out), `"grade"` or
  `{"carve": depth}`, `depth` from 1 to 2,048 (the whole span a catalog
  may grant). `"grade"` and a carve need `editing.heights`. A carve's
  depth is a client's hint (how far below the ground to put a new bed);
  the engine reads only that the style carves.

Anything else, or a member it does not know, refuses the whole catalog.
That includes `walls`, which pull request 12 adds: until then a catalog
with walls does not load, which is the same rule an older editor applies
to any member it does not know. The `catalog` command and the MCP
`catalog` tool list the styles under `road_styles`, each as the catalog
writes it (with `bank: null` and `heights: "none"` when they are left
out), only when the catalog has some.

## The action

`DrawRoad { plane, layer, points, heights, style, radius, seed,
check_walkable, by_terrain, expected }`, `draw_road` in the Action JSON
form and the MCP `edit` tool (the 25th kind):

- `points`: 2 to 256 plane tiles of the active view, no tile twice in a
  row, consecutive tiles at most 4,096 apart along x and along y, and a
  line of at most 4,096 tiles over all segments (`1 + Σ steps`, each
  joint counted once).
- `heights`: one integer from -1,024 to 1,024 per point when the style has
  heights; `null` when it has none.
- `style`: the name of an `editing.road_styles` entry.
- `radius`: `null` for the style's radius, or 0 to 8.
- `seed`: an integer from 0 to 2^32 − 1 when the centre or the bank uses a
  palette; `null` when neither does.
- `check_walkable`, `by_terrain`: written only as `true`, as on the other
  kinds.

## The rules (frozen for `draw_road`)

**The band.** The centre is the corridor of the points with the radius
(`corridor::corridor`, ADR 0015: the `(2r + 1)`-square on every cell of
the Bresenham line between consecutive points, clipped to the active
view). The bank is the ring around it: the corridor of radius + width
minus the centre (`corridor::band`). More than 4,096 cells of centre and
bank together refuse the road whole with input.budget, never cut short. A
view holds at most 4,096 tiles ([ADR 0011](0011-view-window-and-edit-area.md)),
so this is only reached in a catalog loaded with a larger cell budget.

**Painting.** Each centre cell gets the centre's value, or the value its
palette draws for the cell from the seed (`scatter::value`, ADR 0005's
frozen draw); each bank cell likewise from the bank. Centre and bank do
not overlap, so one seed drives both. A cell that already holds its value
is left out. With `by_terrain`, defined cell by cell as ADR 0016 defines it
for `paint_stroke`: where the value a cell would get is a terrain's first
prototype, a cell whose value is already of that terrain is left out, so
its variant survives; for a variant or a value in no terrain the member
changes nothing. It is refused with input.invalid when the profile's
transitions do not govern the style's grid.

**The grade** of a centre cell. Each pair of consecutive points is a
segment with ADR 0015's axis from its first point to its second and the
heights recorded at both. For each segment in order, every cell of that
segment's own corridor (radius r around its line) is considered:

- a cell the segment's slab holds (`0 ≤ (c − a)·(b − a) ≤ L²`) takes the
  axis height `h(a) + ⌊(2·Δh·t + L²) / (2·L²)⌋`, ADR 0015's rounding (to
  nearest, an exact half upward);
- a cell before the segment's start takes the start point's height, unless
  the segment is the first; a cell past its end takes the end point's
  height, unless the segment is the last.

A cell some slab holds takes the height of the last such segment in order;
a cell no slab holds takes the point height of the last segment that gave
it one. So a straight road is exactly the ramp with the same points; at a
turn, the outer corner's wedge, which no slab holds, is level at the
corner point's height, and where two segments overlap the later one wins,
as a continued ramp's corner takes the second ramp's heights. Cells before
the first point and past the last are left out, so a continued road never
rewrites the previous road's end. Every grade lies between the recorded
heights, so in the range.

**Heights.** With `"grade"` each graded cell becomes its grade. With
`{"carve": depth}` the recorded heights are the bed (decision 8), graded
by the same rule, and each graded cell becomes `min(height, bed)`:
lowered to the bed where the ground is above it, and left as it is where
it is at or below it. A carve never raises a cell, so a river drawn
through a dip stays a dip, and on sloping ground it follows the bed's
slope instead of ending in a cliff. The depth plays no part. Cells
already at their height, and cells of chunks that do not exist, are left
out (a height is the ground's; a chunk the painting creates gets no
heights in the same step). The bank's heights are never
touched: the edges from the centre to the bank are the road's side walls.

**The slope check.** With `check_walkable`, the graded cells (before cells
of missing chunks are left out) must be 4-connected, as for a ramp (radius
0 off an axis is not), and every side edge between two graded cells of
existing chunks must rise at most `movement.max_step` after the road;
otherwise the whole road is refused with target.unsupported, naming the
steepest edge (the first in `[x, y]` order among equals) and its rise.
Edges from a graded cell to anything else (the bank, the end caps, the
ground beside the road) are side walls and are exempt. Nothing is changed
to pass: a road that passes is the same transaction as without the check.
It is refused with input.invalid for a style without heights, and with
target.unsupported when the profile has no `movement`.

**The transaction.** One transaction of at most two operations: the
ground `terrain.set` on the style's grid with every painted cell in
increasing `[x, y]` order, then the `terrain.set` on `height` with every
changed height in the same order, each cell expecting its committed value.
Either is left out when it changes nothing; the road is refused with
change.none when both are empty. Undo is World's exact inverse, one step.

## The refusal order

No refusal code is new.

1. The road's own rules: fewer than 2 points, a point twice in a row,
   heights not one per point (input.invalid); more than 256 points, a
   segment over 4,096 steps, a line of more than 4,096 tiles over all
   segments (naming the count), a radius over 8, a height over 1,024
   either way (input.budget).
2. The style: no style of that name (grant.missing). The catalog reader
   refuses a style whose grants are missing, and the catalog is checked
   again before every prepare, so a style the road names always has them.
3. The seed: missing for a style that uses a palette, or given for one
   that does not (input.invalid).
4. `by_terrain` on a grid the transitions do not govern (input.invalid);
   `check_walkable` for a style without heights (input.invalid) or a
   profile without `movement` (target.unsupported).
5. A point outside the active view (scope.outside_view).
6. The heights: missing for a style with heights, or given for one without
   (input.invalid); a height outside the granted range (grant.missing,
   naming the point; never clamped). For a carve the heights are the bed,
   checked directly. Every grade lies between the point heights, so
   checking each point checks every cell.
7. The corridor's cap (input.budget).
8. With `check_walkable`, graded cells that are not 4-connected
   (target.unsupported).
9. A height that would stack past 32 bits on its layer
   (target.unsupported).
10. With `check_walkable`, the slope (target.unsupported).
11. Nothing to change (change.none).

## Implementation decisions (this pull request, not the owner's)

These were chosen by the implementing agent; the owner can revisit any of
them before the kind is released.

- **The slope check's member is `check_walkable`, not `walkable`.** The
  brief that set this work up wrote `walkable`, but owner decision 1 of
  ADR 0015 gives the refusing check "its own member name, so the clamp's
  `walkable` keeps its meaning". A road with `walkable` is refused with
  action.invalid, as a ramp is.
- **Heights apply to the centre only.** The bank keeps its heights. A
  river's banks stay at ground level beside its carved bed, and a graded
  road's bank becomes its shoulder; the step from centre to bank is a side
  wall. A style that wants a graded shoulder can widen its centre instead.
- **The corner wedge takes the corner's height**, the clamped position
  ADR 0015 kept "for later rules", rather than being left out, which would
  leave a hole in the road at every turn. The end caps are left out, as a
  ramp's are, so roads continue without rewriting each other.
- **The line is bounded over the whole road**: at most 4,096 tiles,
  `1 + Σ steps` over the segments. Each segment alone is bounded at 4,096
  steps, but 256 points zig-zagging across a 4,096-tile view would have a
  line of about a million tiles, and the band and the grade each stamp a
  square on every line tile (about 2 s in a release build at radius 8 and
  bank 2). With the bound the work is at most 4,096 squares of up to 25 ×
  25 cells per pass, whatever the number of points, and the longest
  straight line across any view still fits.
- **A point twice in a row is refused**, as the desktop's road never
  records one, and a segment with no direction has no axis.
- **Consecutive points, not distinct points**: a road may cross itself or
  come back to an earlier point.
- **Styles are listed whole** in the `catalog` reports, filtered by name
  with `--match` like palettes, and not paged: 32 styles at most.
- **Preview.** `Session::draw_road_changes` answers what a road would
  change, from the same planning function as the dispatch, refused as a
  dispatch would be. The desktop previews a road being drawn by passing
  the points clicked so far, with the heights sampled at them; there is
  no line to the pointer (pull request 11).
- **Versioning (ADR 0004).** A new kind: an editor from before it refuses
  a `draw_road` action with action.invalid ("unknown action kind"), and a
  catalog with `road_styles` with "unknown or missing catalog key".

## Continuing a road

Within one view, a road from the last road's end point, with that point's
committed height as its first height (read with the `tile` tool, or by
the desktop), joins without a step. For a carve that height is the bed
the last road left there, which the new road records as its own first
bed height, so the bed continues level or on its slope (decision 8). The
shared point gets exactly that height, the new road leaves out the cells
behind its start, and straight on every row across the joint keeps its
slope. At
a turn the tiles both roads cover take the second road's heights, as for
ramps. Across a window border the next road starts on the tile beside the
previous end; the edge across the border is read by no height rule.

## What pull request 12 adds

(Done: [ADR 0020](0020-road-walls.md) records the walls as built,
including where they sit, the measured cap and two refusals added to the
order above.)

Walls: a `walls` member of a style (a table from a sides mask, N 1, E 2,
S 4, W 8, to a granted object prototype), wall cells rasterised
4-connected along the path, one `object.insert` per piece in the same
transaction with generated uids (the step origin's uid list and
`applied.placed`, as for `place_objects`), the occupied-tile warning, a cap
measured on publication, and pieces that join existing pieces of the same
style at the road's ends. It will also say where walls go relative to the
corridor.

## Not decided here

The desktop's style picker and preview (pull request 11), walls (pull
request 12), and clearing the objects in a road's corridor, which the
design left out and could follow with ADR 0018's rule. A smooth or
flatten height option, stairs and widening shoulders are not offered.
