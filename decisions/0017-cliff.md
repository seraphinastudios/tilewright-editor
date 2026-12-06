# ADR 0017: cliff heights along a line

Status: accepted, 2026-12-06 (issue #58, terrain tools pull request 4 of 12).

A cliff is a drop someone means: a clean, straight edge with high ground
on one side and low ground on the other. No tool could draw one. The
brush is a square or a disc, so a lowered stroke has ragged sides, and
with Keep walkable ([ADR 0012](0012-keep-walkable.md)) on, the clamp
turns a lowered stroke into a ramp, which is the opposite of what was
asked for. This pull request adds the engine half of the Cliff tool: a new
kind, its wire form and its MCP schema entry. It reuses the corridor, the
axis and the covered cells of the ramp ([ADR 0015](0015-ramp.md)). The
desktop tool is pull request 6.

## Owner decisions, 2026-12-05

1. **Shape: two flat shelves** at a recorded `top` and `bottom`, with `top
   > bottom`, so the drop is exactly `top − bottom` along the whole line.
   (The alternative, lowering only the low side by a recorded amount and
   keeping its relief, gives no exact drop on uneven ground.)
2. **Line: one straight segment per stroke.** Polyline cliffs need a
   nearest-segment side rule with tie-breaks at the joints; they are left
   for later.
3. **Edge: sheer only, with no seed.** A jagged edge is left for later.
4. **Keep walkable: cliffs are exempt.** A cliff is the one shaped edit
   whose recorded intent is a non-step, so neither the clamp nor the ramp's
   slope check applies to it (see below).
5. **Recording form: points, as for the ramp.** Both heights are recorded
   explicitly, never sampled, and must lie in the grant `editing.heights
   {min, max}` ([ADR 0006](0006-catalog-heights.md)). This settles where
   the second height comes from: the desktop fills both (pull request 6),
   and an agent names both.

## The action

`CliffHeights { plane, layer, from, to, radius, drop, top, bottom,
expected }`, `cliff_heights` in the Action JSON form and the MCP `edit`
tool (the 23rd kind). `from` and `to` are plane tiles of the active view,
two different tiles at most 4,096 apart along x and along y. `radius` is
the width, as for a ramp: 0 is the line alone, at most 8. `drop` is
`"left"` or `"right"`. `top` and `bottom` are integers from -1,024 to
1,024 that the granted range must hold, `top` above `bottom`. There is no
`walkable` and no `check_walkable`.

## The rule (frozen for `cliff_heights`)

These are part of what a recorded cliff means; a different rule needs a
new kind.

- **The covered cells** are exactly a ramp's with the same `from`, `to`
  and `radius` (ADR 0015, "The rule"): the corridor of `radius` around the
  Bresenham line from `from` to `to`, clipped to the active view, refused
  whole with input.budget past 4,096 cells and never truncated, then kept
  only where `0 ≤ t ≤ L²`, with `d = to − from`, `L² = d·d` and `t = (c −
  from)·d` in 128-bit integers. Cells of chunks that do not exist are left
  out, and so are cells already at their new height.
- **The side.** With `cross(c) = dx·(y − from_y) − dy·(x − from_x)`, in
  128-bit integers, in plane coordinates (x grows to the right and **y
  grows downward**, as the tile coordinates and the top-down view do):
  - `cross(c) < 0`: the cell is on the **left**, seen from `from` looking
    toward `to`;
  - `cross(c) > 0`: the cell is on the **right**;
  - `cross(c) = 0`: the cell lies exactly on the line through both ends.

  In the usual mathematical frame, with y growing upward, left is the
  positive side; here y grows downward, so the signs are swapped. A cliff
  drawn toward growing x (east on the top-down view) has its left toward
  smaller y (up the screen) and its right toward growing y (down the
  screen); drawn toward growing y (south), its left is toward growing x
  and its right toward smaller x.
- **The heights.** Cells on the `drop` side become `bottom`. Every other
  cell becomes `top`, **including the cells on the line**: the line is the
  top's edge, so the drop happens just past it.
- **One `terrain.set`** on the `height` grid, each cell expecting its
  committed height: one transaction, one undo step, and undo is World's
  exact inverse. A height that would stack past 32 bits on its layer is
  refused with target.unsupported, as for every height edit.

So every side edge between two covered cells on different sides of the
line drops by exactly `top − bottom`, and every other side edge between
two covered cells is level. The band's outer edges meet the ground
wherever it lies.

### Worked example

`from` (2, 1), `to` (6, 3), so `d` = (4, 2):

| Cell | `cross` | Side | `drop: "right"` | `drop: "left"` |
|---|---|---|---|---|
| (3, 3) | 4·2 − 2·1 = 6 | right | `bottom` | `top` |
| (5, 1) | 4·0 − 2·3 = −6 | left | `top` | `bottom` |
| (4, 2) | 4·1 − 2·2 = 0 | on the line | `top` | `top` |

On the screen the line runs down and to the right from (2, 1); (3, 3) is
below it and (5, 1) above it. The desktop's Cliff tool (pull request 6)
can label the low side from this table alone. A golden test pins it,
together with a picture of every height of a radius-1 cliff from (1, 1) to
(9, 4) both ways.

## Continuing a cliff

- **The covered cells stop at the ends**, as a ramp's do: the corridor's
  squares reach up to `radius` cells past each end, and those cells are
  left out. This was chosen deliberately, for the reasons the ramp gives
  for joining without a step: a cliff then drops exactly between its two
  drawn ends and no further, and a cliff continued from another one's end
  never rewrites the first one's cells. Covering the squares past the ends
  would make every cliff `radius` cells longer than drawn, with a corner
  where it stops, and a continued cliff at a turn would inherit a stub of
  the first one's side pointing the wrong way.
- **Straight on, the join is exact.** A second cliff from the first one's
  `to`, on the same line, with the same `drop`, `top` and `bottom`: the
  side of a cell depends only on the line, which both share, so the two
  cliffs agree on every cell they both cover (the row across the joint,
  `t = L²` for the first and `t = 0` for the second, which the second
  leaves out as already at its height). Together they give every covered
  cell the height the one long cliff's rule gives it. Tests check this
  along an axis and along two diagonals.
- **Across windows.** Windows do not overlap and an edit never crosses a
  window border ([ADR 0011](0011-view-window-and-edit-area.md)), so the
  next window's cliff starts on the tile beside the previous end. On the
  same line with the same shelves, the edge across the border is exact
  too: both sides hold recorded heights, not sampled ones. A test checks
  it.
- **At a turn it is not exact.** The tiles both cliffs cover take the
  second cliff's side. Near the joint, within the radius, a tile on the
  first cliff's line (top) can lie on the second cliff's low side, so the
  edge jogs: east from (2, 10) to (12, 10), then south to (12, 20), both
  radius 2 and dropping right, leaves (10, 10) and (11, 10) at `bottom`
  beside (9, 10) at `top`. A test pins this. How the desktop's Cliff tool
  handles a turn is left to pull request 6.

## A step is refused

When the World profile has `movement`, a cliff whose drop (`top −
bottom`) is at most `movement.max_step` is refused with target.unsupported:
"a cliff drop of 2 (top 2, bottom 0) is at most the profile's
movement.max_step 2, so it can be walked: that is a step; use Flatten".
Such an edge is a step under World's reference rule (FORMAT.md section
5.1), so it is not a cliff, and Flatten draws it. Without `movement` there
is no step to compare with, and any drop of at least 1 is drawn.

## Cliffs are exempt from Keep walkable

A cliff has no `walkable` and no `check_walkable`, and the Action JSON form
refuses either member on this kind, `true` or `false`, as it refuses them
on every kind they do not belong to:

- **The clamp** (`walkable`, ADR 0012) bounds each changed cell by the
  unchanged tiles around it, `max_step` per tile of distance. On a cliff it
  would grade the drop away into a ramp, which is exactly the result the
  user did not ask for.
- **The slope check** (`check_walkable`, ADR 0015) refuses an edit with a
  side edge steeper than `max_step`. Every cliff has such edges by design,
  since its drop is more than `max_step`, so it would refuse every cliff.

The desktop's J toggle is left unchanged while Cliff is selected
(pull request 6).

## After a cliff: smoothing and flattening with J on

The ADR 0012 clamp keeps cliffs: among cells it cannot bound, those at a
steep edge of the committed ground are held at their height first, and two changed side
neighbours whose clamped heights still differ by more than `max_step` are
both held. So a later flatten or smooth with `walkable` near or across a
cliff grades the shelves' outer edges toward the ground around them and
leaves the cliff itself intact. A test flattens a band across a cliff of
12 under a `max_step` of 2 with `walkable`, and every edge across the line
still drops by 12. Without `walkable` the sculpt tools apply their own
rules alone, so a smooth across a cliff smooths it away, as it would any
other slope.

## Implementation decisions (this pull request, not the owner's)

These were chosen by the implementing agent; the owner can revisit any of
them.

- **Names.** `drop` names the low side, as the design did. `top` and
  `bottom` are the shelves' heights. `radius` is the ramp's name for the
  same quantity, so `draw_road` and both shaped edits agree.
- **The side lives on the axis.** `Axis::cross` in the corridor module
  gives the signed side of a cell, next to `Axis::position` and
  `Axis::spans`; the cliff module adds only the rule that turns a side
  into a height. No line, corridor or connectivity code is copied.
- **No connectivity check.** The ramp refuses `check_walkable` on cells
  that touch only at corners, because its slope check needs side edges. A
  cliff has no check, so radius 0 on a diagonal is drawn as a thin
  staircase of top and bottom cells. The drop is still exact on every side
  edge between two of its cells; a test checks every radius from 0 to 8.
- **Wire form.** `from` and `to` are `[x, y]` pairs of World-range
  integers and `drop` a string. The reader checks, in member order, the
  points' form, the radius, the side, both heights' bounds, then that the
  points are two different tiles at most 4,096 apart, then that `top` is
  above `bottom`, all with action.invalid, since the engine could never
  record such a cliff. The writer refuses the same values with the same
  messages, in the same order.
- **Refusal order in the engine.** The cliff's own rules (input.invalid
  for one tile twice; input.budget for the line, radius and heights;
  input.invalid when `top` is not above `bottom`), the grant and both
  heights (grant.missing, naming the height and the range), the step
  (target.unsupported, after the range and before the view, where the
  ramp checks `movement`), both points in the active view
  (scope.outside_view), the corridor's cap (input.budget), a height
  stacking past 32 bits, and no change (change.none, counting the cells
  already at their height and those in chunks that do not exist). No
  refusal code is new.
- **A preview.** `Session::cliff_changes` answers which cells a cliff
  would change, from the same code as the dispatch, refused as a dispatch
  would be, for the desktop's preview in pull request 6.
- **Versioning (ADR 0004).** A new kind: an editor from before it refuses
  a `cliff_heights` action with action.invalid ("unknown action kind").

## Not decided here

The desktop Cliff tool, its key and its handling of turns (pull request
6), polyline and jagged cliffs, and road carving (pull request 10).
