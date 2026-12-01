# ADR 0012: keep walkable, a recorded ramp clamp

Status: accepted, 2026-12-01 (tilewright-world#44, pull request D of four).

World's profile `movement` (`max_step`, `fall_unit`) now has a reference
rule (World FORMAT.md section 5.1): each side edge between two tiles of
chunks with content on one plane and layer is a step both ways when the
heights differ by at most `max_step`; a larger climb is blocked and a
larger drop a fall. The editor marks those edges on the height tint
(editor#128). Raise, lower, flatten, smooth and road grading
([ADR 0006](0006-catalog-heights.md), [ADR 0007](0007-flatten-heights.md),
[ADR 0008](0008-smooth-heights.md)) know nothing of it, so a stroke easily
leaves a cliff no one meant. Their per-cell rules are frozen as part of
what their recorded steps mean, so changing which heights a step writes
needs a new recorded field.

## Owner decisions, 2026-11-28 and 2026-12-01

1. The format defines one reference rule for analysis; a game may move
   differently. Four side neighbours, stored heights, same plane and layer,
   object `z` ignored; edges into a missing chunk are not judged.
2. **A ramp clamp with a recorded `walkable` field** (chosen over warning
   only and over refusing): each changed cell may differ from the nearest
   unchanged tile of an existing chunk by at most `max_step` per tile of
   distance, so the result leaves every edge the edit touches a step both
   ways. A single ring is not enough (a raise of 20 with `max_step` 4
   leaves a jump of 16 inside the brush).
3. **Default on in the desktop** when the profile has `movement`, and
   unavailable without it; **off in the MCP server and proposals** unless
   the field is given, so old recorded steps keep their meaning.

## The brief's terms (coordinator)

- `walkable` is optional on `adjust_heights`, `flatten_heights` and
  `smooth_heights`, `false` by default; road grading records a flatten or
  a smooth, so it carries the field too. Refused without `movement`.
- The clamp runs after the tool's own rule and the range, keeps the result
  in the range, and leaves out cells it moves back to their old height. It
  computes in 64 bits, reads only the edit's cells and the active view,
  and a missing or empty chunk breaks a path.

## Implementation decisions (this pull request, not the owner's)

These were chosen by the implementing agent; the owner can revisit any of
them.

- **`d` runs along changed cells.** The brief's distance runs through
  tiles of existing chunks. Counting paths through unchanged tiles would
  let a cliff the edit does not touch bound cells far from it: a cliff of
  400 in view leaves no height for any cell within 50 tiles at `max_step`
  4. The edges between unchanged tiles are the ground's own, so the bound
  from `u` follows paths whose every tile but `u` is changed. It counts
  fewer paths, so it is never tighter than the brief's bound, and it is
  still enough to make every edge the edit touches a step. Only the
  changed cells and their side neighbours are read, and only unchanged
  tiles beside a changed cell seed the search. Measured in release: a
  1-cell stroke 0.4 µs, a 25-cell one 3.6 µs, a band of 1,088 cells across
  a cliff 0.3 ms, a whole 64 x 64 view 1.2 to 1.6 ms. The desktop keeps the
  last plans of a running stroke, so a frame plans it once.
- **A cell that cannot meet its bounds is held, not refused.** When the
  clamp interval and the range do not meet (a band between a cliff's foot
  and top that is too narrow to ramp), the cell keeps its height and
  counts as unchanged, and the bounds are worked out again; refusing the
  whole edit would make any brush stroke that touches a cliff fail, with
  the toggle on by default. Of the cells with an empty interval, those
  whose own unchanged neighbours already leave no height and those at a
  steep edge of the ground as it is (a cliff's edge) are held first:
  holding them can make room for the cells behind them, whose intervals
  were empty only through them, so a band across a cliff keeps the cliff
  and grades the ground on either side. Cells that their unchanged
  neighbours alone pin are held at once, before any bound is worked out,
  and so in turn those that this pins: a corridor that can only be held
  is held in one pass rather than one tile a round. Only when there are none are all
  the cells with an empty interval held. Only when every cell is held is
  the edit refused, with change.none.
- **An edit is reduced, never reversed.** The interval is also met with
  the heights from the cell's height before to the rule's new height, so
  a raise never lowers a cell, a lower never raises one, and a smooth
  moves a cell only part of the way toward its smoothed height. Without
  it a raise of 8 on a spike of 20 among tiles at 0 (`max_step` 4) wrote
  4: the edit said "raise" and lowered the cell by 16. Such a cell now has
  an empty interval and is held.
- **Changed neighbours are checked too.** The clamp bounds each cell by
  the unchanged tiles only, so where none reach (the edit covers a whole
  island of the view) or the rule's own heights jump (a raise across a
  cliff inside the brush, a smooth's rounding next to a missing chunk),
  two changed neighbours could still differ by more than `max_step`.
  **Both cells of such a pair are held**, never one, and the bounds
  worked out again: choosing one would need a rule of its own, with edge
  cases of its own, and holding both is safe. For example, a 1-tile pit at
  0 in ground at 10 under a 3 × 3 raise by 8 (`max_step` 4) survives: the
  pit and its four side neighbours keep their heights and the corners
  rise to 14. With this the
  guarantee holds for any ground, not only ground whose unchanged edges
  were steps: every judged edge between two tiles of the view that
  touches a changed cell is a step both ways. A cliff the edit runs into
  stays, and the cells at it keep their heights.
- **A chunk the rule changes counts as present** whether or not it held
  content, as it may hold content afterwards; untouched empty chunks count
  as missing. Reading a touched chunk as present is conservative: if it
  ends empty its edges are not judged anyway.
- **The view's edge is not considered**, as the brief says: an edge from a
  changed cell on the view's edge to the tile beyond it may be steep. The
  view is thus an input of a walkable step, as it already is of smooth.
- **The wire form writes `walkable` only as `true`.** A step without it is
  the step recorded before the field existed, byte for byte; `"walkable":
  false` is refused in a proposal (each kind has one form), and the MCP
  server drops a `false` before reading the action, so a client may send
  it. An editor from before this field refuses a proposal holding it with
  `proposal.invalid`, as it does an unknown member, rather than replay it
  without the clamp.
- **The desktop toggle is "Keep walkable", key J**, in Sculpt mode's rows
  and after Grade road's rows (only with a height grant, so the rows of
  catalogs without one are unchanged). It is kept across modes; without
  `movement` its row says "Keep walkable: no movement" and J and the row
  are refused with the reason. A stroke fixes `walkable` at its press; its
  preview marks and counts the clamped plan ("(kept walkable)", "N held to
  keep it walkable"), and Review notes how the clamp changed the rule's
  result.

## Out of scope

Pathfinding and reachability, lint, object `z`, stairwells and portals,
any World or dependency change.
