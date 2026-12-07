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
the width, as for a ramp, but from 1 to 8 (see "Radius 0 is refused"). `drop` is
`"left"` or `"right"`. `top` and `bottom` are integers from -1,024 to
1,024 that the granted range must hold, `top` above `bottom`. There is no
`walkable` and no `check_walkable`.

## The rule (frozen for `cliff_heights`)

### Radius 0 is refused

With radius 0 there would be no shelves, only the line's own Bresenham
cells. Along an axis or at 45° every one of them lies exactly on the line,
so all would become `top`: a ridge, not a cliff. On other lines they form
a one-cell staircase that drops across the line only at scattered side
edges: on the golden line from (1, 1) to (9, 4), the side neighbours
(3, 2) and (4, 2) lie at `cross` +2 and −1 and drop fully, but the
staircase has no shelf on either side of the line. A cliff therefore needs a radius of at least 1, and radius 0 is
refused with input.invalid ("a cliff needs a radius of at least 1 so both
shelves are drawn"), after the radius's upper bound and before the
heights. The MCP schema gives `radius` a minimum of 1, and the Action JSON
reader and writer refuse 0 with action.invalid ("a cliff radius is an
integer from 1 to 8"). A ramp keeps radius 0.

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
  next window's cliff starts on the tile beside the previous end. The join
  is exact only for a line along x or y that crosses the border at a right
  angle: each slab then ends exactly at the border, every tile beside it
  is covered, and both sides hold recorded heights, not sampled ones. A
  test checks it. On any other line each slab ends on a line square to the
  cliff through its end, which meets the border at an angle, so tiles near
  the border within the radius lie in neither slab and keep their ground
  heights. For example, in the window [0, 0, 16, 32] a cliff from (0, 0)
  to (15, 15) and in [16, 0, 16, 32] one from (16, 16) to (31, 31), both
  radius 1, leave (15, 16) and (16, 15) uncovered; a test pins this. No
  cliff on that line can cover them from either window: a cliff whose
  points lie in the west window covers only tiles at or before (15, 15)
  along the axis, and (15, 16) lies half a step past it (the same holds
  for (16, 15) in the east window). Those tiles keep their ground height
  and must be set with another height tool, such as Flatten. How the
  desktop's Cliff tool handles this is left to pull request 6.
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

The ADR 0012 clamp does not always keep a cliff. It holds the cells at a
cliff's edge only when unchanged tiles beside the edit anchor them (the
cliff's own cells left outside the edit bound the changed cells next to
them), or when holding them is the only way to meet the bounds. Where that
happens, a later flatten or smooth with `walkable` grades the shelves
around the held cells and leaves those edges across the line at the full
drop. A test flattens a band four tiles wide across a cliff of 12 under a
`max_step` of 2 with `walkable`: the cliff's cells on both sides of the
band stay unchanged, and every edge across the line still drops by 12.

Where nothing anchors the edge, the clamp grades the cliff away like any
other slope. A second test pins this limit: a cliff from (0, 10) to (31,
10), radius 3, `top` 12 and `bottom` 0, on flat ground under a `max_step`
of 2, then a flatten to 6 with `walkable` over every column of rows 7 to
14. No cliff cell lies beside the edit, so every edge across the line ends
level. The desktop should not tell people that J protects a cliff. Without
`walkable` the sculpt tools apply their own rules alone, so a smooth
across a cliff smooths it away too.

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
  that are not all 4-connected, because its slope check needs a side edge
  across every hop. A
  cliff has no check; its radius of at least 1 always gives 4-connected
  cells (ADR 0015). The drop is exact on every side edge between two of
  its cells; a test checks every radius from 1 to 8.
- **Wire form.** `from` and `to` are `[x, y]` pairs of World-range
  integers and `drop` a string. The reader checks, in member order, the
  points' form, the radius, the side, both heights' bounds, then that the
  points are two different tiles at most 4,096 apart, then that `top` is
  above `bottom`, all with action.invalid, since the engine could never
  record such a cliff. The writer refuses the same values with the same
  messages, in the same order.
- **Refusal order in the engine.** The cliff's own rules (input.invalid
  for one tile twice; input.budget for the line and a radius past 8;
  input.invalid for radius 0; input.budget for the heights; input.invalid
  when `top` is not above `bottom`), the grant and both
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

Polyline and jagged cliffs. Road carving (pull request 10) has since been
decided in [ADR 0019](0019-draw-road.md). The desktop Cliff tool, its key
and its handling of turns are settled by the amendment below.

## Amendment, 2026-12-06: the desktop Cliff tool (pull request 6)

The owner chose, on 2026-12-06, that the desktop samples the low side for
the drop ("Sample the low side"). The exact neighbour rule, the words and
the rest were chosen by the implementing agent; the owner can revisit
them.

- **Gesture.** Sculpt mode's sixth tool (F after Ramp). Press on a tile of
  the top edge and release on the other end of the edge; only the two
  tiles count. The brush radius is the cliff's, so `[` and `]` set its
  width; radius 0 is refused by the engine in its own words.
- **`top`** is the committed height of the pressed tile, read once at the
  press as Flatten reads its target, and refused the same way on a tile
  without a chunk or outside the granted range.
- **`bottom`** is the committed height of the tile just across the line
  from the pressed tile on the low side. The line has a direction only
  once the pointer is on a second tile, so it is read for the preview
  from the tile under the pointer, and again at the release, both from
  the committed World. The step does not apply: the step rows are dimmed
  for Cliff and keys 1 and 8 do nothing.
- **Just across the line** (frozen for the desktop tool,
  `line_stroke::across`). With `d = to − from`, take the four side
  neighbours `n` of `from` (`from` plus (0, −1), (1, 0), (0, 1) or
  (−1, 0)). Keep those strictly on the low side by this ADR's sign rule
  (`cross(n) = dx·(n_y − from_y) − dy·(n_x − from_x)`, negative for
  `"left"`, positive for `"right"`). Of those, take the one farthest from
  the line, the largest `|cross(n)|`; and of two equally far, which only a
  45° line has, the one farther along the line toward `to`, the larger
  `(n − from)·d`. The two tied neighbours of a 45° line always differ
  there (one lies at `+|dx|`, the other at `−|dx|`), so the rule picks
  exactly one tile for every direction, and the two sides pick different
  tiles. Worked examples from `from` (2, 2):

  | `to` | `d` | `"left"` | `"right"` |
  |---|---|---|---|
  | (6, 2) | (4, 0) | (2, 1): `cross` −4 | (2, 3): `cross` 4 |
  | (5, 5) | (3, 3) | (3, 2): `cross` −3, along 3; (2, 1) ties at −3 but lies at −3 along | (2, 3): `cross` 3, along 3; (1, 2) lies at −3 along |
  | (7, 4) | (5, 2) | (2, 1): `cross` −5, farther than (3, 2) at −2 | (2, 3): `cross` 5 |
  | (3, 6) | (1, 4) | (3, 2): `cross` −4, farther than (2, 1) at −1 | (1, 2): `cross` 4 |

  The tile need not be one the cliff covers: on a line that is neither
  along an axis nor at 45° it can lie behind the press along the line,
  outside the cliff's span, and at the view's edge it can lie outside the
  view. It is the ground the cliff drops to, read once from the committed
  World either way.
- **Refusals, before the release, in the tool's words.** That tile without
  a chunk ("Cliff needs ground just across the line on its low side: tile
  (32, 1) has no map chunk.") or with a height outside the granted range
  ("Cliff refused: tile (30, 2), just across the line on its low side, has
  height 30, outside the granted range -8 to 8; draw the cliff where the
  low side is inside it."), as for Flatten's start tile; and a low side
  that is not lower than the top ("The low side is not lower than the top
  edge: tile (1, 1), just across the line, stands at 0 and the top at 0.
  Lower it first, or use Flatten."). With `movement`, a sampled drop of at
  most `max_step` is still the engine's step refusal ("that is a step; use
  Flatten").
- **Side.** `drop` is chosen before the drag with the one free key, I (the
  row "Low side: left of the drag  I"), left by default and kept across
  tools and modes. The words are this ADR's convention, seen from the
  press looking toward the release, so they never have to be guessed; a
  running gesture keeps the side it began with.
- **Keep walkable.** While Cliff is chosen the row reads "Keep walkable:
  not for Cliff", J is refused in words, and the toggle keeps its setting
  for the other tools.
- **Turns and window borders.** Each drag is one straight cliff; the tool
  does nothing special at a turn or a border. Continued straight on from
  the last end, the tile just across the line is the first cliff's
  bottom for a line along x or y; on other lines the tie-break or the
  slope can pick the tile just past the first cliff's end, which is
  ground the first cliff did not set (with the low side lowered first,
  as for any cliff, it is lower too). After a first cliff along x or y,
  a turn toward the low side of up to 45° samples its bottom shelf and
  is drawn: after
  (0, 0) to (10, 0) dropping left, a drag from (10, 0) to (20, −3), or to
  (14, −4) by the tie-break, samples (10, −1). A turn sharper than 45°
  samples a tile on its top shelf: (9, 0), on its line, for a drag to
  (12, −4). After a slanted first cliff the sampled tile depends only on
  the second drag's direction, so the threshold moves with the slope,
  and the tile can lie on the top shelf off the line (after (0, 0) to
  (4, 2) dropping left, a turn up from (4, 2) samples (3, 2)), on the
  bottom shelf after a turn sharper than 45° (after (0, 0) to (11, 1), a
  drag from (11, 1) to (21, −8) samples (11, 0)), or past the first
  cliff's end after a shallower one (after (0, 0) to (4, 7), a drag from
  (4, 7) to (10, 14) samples (5, 7)). A drag at the corner that
  samples the top shelf is refused as not lower; the segment is drawn from its far end
  back to the corner with the other side, so that both samples come from
  ground the first cliff did not set (its low side lowered first, as for
  any cliff). The live preview marks the
  cells the release changes, so a jog at a turn shows before the release,
  and the tiles near a border that no cliff covers (see "Continuing a
  cliff") are left unmarked; Flatten sets them.
