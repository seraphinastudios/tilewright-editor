# ADR 0020: wall pieces in styled roads

Status: accepted, 2026-12-06 (issue #58, terrain tools pull request 12 of
12).

[ADR 0019](0019-draw-road.md) made a styled road one `draw_road` step of
ground and heights, and left walls for this pull request. Walls are
objects, so until now they went down one at a time or in stamps of at
most 64, with no orientation. This pull request adds an optional `walls`
member to a road style: a table from a sides mask to a granted prototype.
A road whose style has one places a piece on every tile of its centre
line, oriented by the tiles around it, in the same transaction and undo
step as its ground and heights. The action is unchanged: walls come from
the style.

## Owner decisions, 2026-12-05

1. **Orientation by a sides mask** (north 1, east 2, south 4, west 8)
   over the road's own wall tiles, computed in the editor. The style's
   table maps each mask to a prototype. Existing walls are left
   untouched; decision 2 only reads them, and decision 8 is the one
   exception that changes any.
2. **Continuable.** At a road's two ends a piece also counts adjacent
   existing pieces of the same style, so a wall continued into the next
   window joins it. (Decision 8 later made one exception to "existing
   pieces are never replaced or rewritten".)
3. **The wall's line is 4-connected**, because Bresenham's diagonal steps
   leave tiles that touch only at a corner, which breaks the joins.
4. **Generated uids**, one per piece from the session's uid source, as
   `place_objects` draws them, so pieces stay removable one at a time.
5. **Tiles that already hold one of the style's pieces are skipped**, so a
   redrawn wall does not stack pieces.
6. **One transaction.** `draw_road` stays one undo step: the ground
   `terrain.set`, the height `terrain.set`, then one `object.insert` per
   piece.
7. **Game-neutral.** Masks do not depend on the projection; the art is the
   project's.

## Owner decision, 2026-12-06: re-orient the end piece

8. **The one exception to "existing pieces are never rewritten".** At
   each of the road's two ends, an existing piece of the style at or
   4-adjacent to the line's first or last tile whose mask the new wall
   changes is replaced, in the same transaction, by the style's piece for its new
   mask. It keeps its uid, and its inventory is not rewritten; undo
   restores it as part of the road's one step. Every other existing piece
   stays untouched. The reason: seamless walls when continued. Before
   this, a continued wall joined the old one with its new end piece, but
   the old end kept its end piece, so every joint showed a cap.

   "At or beside" (coordinator, 2026-12-06, reading the option the owner
   chose: "the existing piece touching the new stroke's first or last
   tile"): a wall continued within one view starts on the old end tile,
   as ADR 0019 continues roads, so the old end piece is *at* the new
   line's first tile, which is skipped. Covering only pieces beside the
   ends would leave a cap at every such joint, against the decision's
   goal of seamless continued walls.

   **In the active view only** (owner, 2026-12-07). Only a piece whose
   tile lies in the active view is re-oriented. A piece outside it still
   counts, read only, for the new end piece's mask, so the new end joins
   it, but it is never written: at a window border the old end piece
   keeps its end cap. The reason: every edit stays inside the active
   view, agents' included ([ADR 0011](0011-view-window-and-edit-area.md)),
   and the preview must show everything an edit writes.

## The catalog member

`walls` is an optional member of an `editing.road_styles` entry:

```json
{"name": "stone_wall", "grid": "floor", "center": {"value": "stone_floor"},
 "radius": 1, "walls": {"pieces": {
   "1": "wall_end", "2": "wall_end", "4": "wall_end", "8": "wall_end",
   "5": "wall_ns", "10": "wall_ew",
   "3": "wall_corner", "6": "wall_corner", "9": "wall_corner", "12": "wall_corner",
   "7": "wall_tee", "11": "wall_tee", "13": "wall_tee", "14": "wall_tee",
   "15": "wall_cross"}}}
```

- `pieces` names a prototype for **every** mask from 1 to 15, keyed by the
  mask in decimal (`"1"` to `"15"`); every key is required and no other is
  allowed, `"0"` included. A table that maps several masks to one
  prototype is fine.
- Mask 0, a piece that joins nothing, is never placed: a road has at
  least two points, so its wall line has at least two tiles and every
  tile shares a side with the next. Allowing a `"0"` entry that can never
  be used would only hide mistakes.
- Every piece needs an `editing.objects` grant, which also gives the
  piece's render layer and defaults. The catalog reader refuses a piece
  that is not granted, naming its mask, and the engine checks again
  before every prepare (grant.missing), as for the style's values.
- `walls` has no other member. In particular there is no `placement`
  member (see "Where walls sit").
- **A style with walls has a radius of at least 1**, and a road of such a
  style that records a radius of 0 is refused with input.invalid. The
  wall's 4-connected line takes a step along each axis where the
  centre's Bresenham line takes one diagonal step, so at radius 0 the
  extra tile of every diagonal step would carry a piece on ground the
  road neither paints nor grades. At radius 1 every wall tile is a centre
  tile: the line and the Bresenham line of the same two points are within
  one tile of each other on every column (and row), whichever way either
  is traced. A test checks this for every segment up to 15 tiles each way,
  in both directions, and through the engine at radius 1 and 2.

Every rule else of ADR 0019 holds: a style is still named, and a style
changed in the catalog changes what a recorded step prepares. Under ADR
0004's rule for optional members, an editor from before walls refuses a
catalog whose style has `walls` ("unknown or missing catalog key"),
exactly as it did before this pull request, and a catalog without walls
loads exactly as before.

The `catalog` command and the MCP `catalog` tool list each style's
`walls`: `null`, or `{"pieces": {"1": proto, ..., "15": proto}}` in mask
order. Every style gains the member, as `bank: null` is listed for a
style without a bank.

## The rules (frozen for `draw_road`)

**The wall's line.** Between each pair of consecutive points, the
4-connected line between them (`walls::line`), traced from the canonical
end, the smaller of the two in `[x, y]` order, and reversed when that is
the second point, so the line from `a` to `b` and the line from `b` to `a`
have the same tiles and a wall redrawn backwards lands on its own pieces
(change.none). From the canonical end, with `dx` and `dy` the distances
along each axis and `i`, `j` the steps taken so far along each, the next
step is along x when `(2i + 1)·dy ≤ (2j + 1)·dx` and along y otherwise.
The line steps along the axis whose next tile border the straight
centre-to-centre line crosses first, and along x when it crosses a
corner. It has `dx + dy + 1` tiles and never leaves the box of
its two ends, so with both ends in the (rectangular) view, every tile is
in the view. The road's wall line joins the segments' lines, each joint
counted once (`walls::path`). The wall's tiles are the distinct tiles of
that line; a road that crosses or returns over itself visits a tile
twice, and it is still one tile.

**The mask** of a wall tile (`walls::mask`) is the sum of the sides whose
neighbour is a wall tile of the same road: north 1 (toward y − 1), east 2
(toward x + 1), south 4 (toward y + 1), west 8 (toward x − 1), in plane
coordinates, whatever the projection. So a straight run along x is 10,
along y 5, an end 1, 2, 4 or 8, a turn 3, 6, 9 or 12, a road crossing
itself 15, and a road ending on its own line a T (7, 11, 13 or 14).
Neighbours are judged by adjacency, not by the order of the line: a road
that doubles back beside itself makes a wall two tiles thick, whose tiles
join across, as tiles of a tile wall do.

**Joining at the ends.** For the line's first and last tile only, a side
also counts when its neighbour holds, as a top-level object, any of the
style's pieces (any prototype of its table), wherever that tile is: in
the view, or across a window border. Existing pieces count nowhere else.
Continuing on the old end tile itself skips it (see Skipping), and the
new second tile joins it as any wall tile joins another.

**Re-orienting** (decision 8). For the line's first and last tile, when
it holds a piece of the style (and so is skipped), and for each tile
4-adjacent to either that is not itself a wall tile and holds one, taking
the topmost piece if a tile holds several, and only for tiles in the
active view (a piece outside it is read for joining but never written):
its mask before is the sum of its sides whose neighbour holds a piece of
the style, by adjacency alone, so a neighbouring piece placed by hand
counts as one a road placed; its mask after adds, for a piece at an end,
the sides whose neighbour is a wall tile of the new road (as any wall
tile's mask does), and for a piece beside an end only the sides toward
the line's end tiles. A wall tile other than an end does not count
existing pieces, so it would not join a piece beside the end back: an
arm toward it would dangle (an L-shaped start beside an old wall would
give the old piece a T). When the two differ and the table's prototype for the mask
after is not the piece's prototype now, the piece is re-oriented: a `set`
of its `proto` to that prototype (expecting the one it has), and a `set`
of its render `layer` when the new prototype's grant names another,
addressed by tile and stack index. No insert lands on its tile (a
skipped end tile gets none either), so the address is exact. World's `set` changes only those members, so the
object keeps its uid, its fields, its inventory and its place in the
stack; this is the exact form of "replace it, keeping its uid and
inventory". Its fields are the old piece's, not the new prototype's
defaults: defaults are written only when an object is created. A piece
written without a render `layer` gains one, the new grant's: the `set`
adds the member, with no `expect`. Pieces
are re-oriented in increasing `[x, y]` order. So a wall continued from
the old end tile turns the old end piece into a run (or a corner) toward
the new wall, and the joint has no cap.

**Skipping.** A wall tile that already holds one of the style's pieces as
a top-level object gets no new piece. It is still a wall tile, so it
counts for its neighbours' masks.

**Pieces.** Every other wall tile gets one piece: the table's prototype
for its mask, in increasing `[x, y]` order, each written exactly as a
placement writes one (`object.insert` on top of the tile's stack, the
grant's render layer and defaults, a new uid).

**The transaction.** The ground `terrain.set`, then the height
`terrain.set` (each left out when it changes nothing, as before), then
one `object.insert` per piece in that order, then the `set`s of the
re-oriented pieces. The road is refused with change.none only when it
changes no ground, no height, places no piece and re-orients none; the message then also says that all its wall tiles already hold a
piece of the style. A style without walls prepares the same bytes as
before this pull request.

## Uids

Each piece gets a uid drawn from the session's uid source, unused in the
World and among the road's own, in insertion order, exactly as
`place_objects` draws a stamp's (ADR 0009). They are drawn after the plan
and the revision check, so a road refused before its revision check
draws none, as for a stamp; a later refusal (by the uid source or by
World) has used up its draws. Pieces are then
removable one at a time with `remove` by uid, and with `remove_objects`
by area.

**Replay.** A recorded `draw_road` with walls replays byte for byte
except for the uids: given the same World, catalog and view, two
prepares produce sealed transactions that are identical once each
insert's `uid` is replaced by its index and each `result` digest (which
hashes the files the uids are written into) by its index; the `base`,
every terrain cell, every tile, prototype, render layer and default, and
the order are identical. With the same uid material (a seeded source,
as tests use) the bytes are identical. This is the exception ADR 0009 Q4
already made for stamps.

## Where walls sit

**On the road's centre line.** A walled style is a road whose line is
the wall: a "stone wall" is a style with a narrow centre (a stone floor
under the wall, radius 1) and walls. The alternative, walls along both
edges of the corridor, was weighed and not built:

- the corridor's edge is the boundary of a union of squares along a
  Bresenham line, which on a diagonal is a staircase two tiles deep in
  places, so it would need its own frozen rule for which edge tiles are
  wall tiles and how they join;
- it closes at the end caps unless a further rule leaves them open, so a
  walled road would be a sealed box;
- both edges would join each other wherever the corridor is narrow.

Each of these is a new frozen rule with edge cases of its own, and the
centre line needs none. A walled road (a lane between two walls) can be
drawn today as two wall roads beside a lane. Should both edges be wanted,
a `placement` member can be added to `walls` later: an editor from
before it refuses a catalog that has it, under ADR 0004's rule.

## The cap

**1,024 pieces per road, placed and re-oriented together**, refused
whole with input.budget naming the counts ("the road's wall would place
1056 pieces and re-orient 0, more than the 1024 one road writes; draw it
as shorter roads"), never cut short. Skipped tiles do not count.
Re-oriented pieces count because that is simpler than a second bound, and
they are at most eight (the end tile and three beside it, at each end), each a `set` that reads and
edits one chunk as an insert does. A view of 4,096 tiles can hold a wall line of more than
4,096 tiles (a 4-connected line takes `dx + dy` steps where the road's
line takes the larger of them), so the cap is reachable.

World charges each operation its own size, the size of every document it
reads, once per operation, and the size of each edit it makes
(TRANSACTIONS.md, section 11), against a work limit of 4 GiB, and History
runs the undo check, whose rounds are each held to the same budget. An
insert reads and edits the chunk that receives it, so its cost is about
twice that chunk file, and the worst case is every piece in one chunk at
the largest size a session loads. Unlike a removal, an insert grows the
chunk, so the worst chunk is one that, with all 1,024 pieces added, is
still just under the bound.

Measured on 2026-12-06 with
`cargo test -p tilewright-editor-ui --test road_walls measure_the_cap -- --ignored --nocapture`
(World 0.2.6, the workspace's dev profile, which optimises
dependencies), by bisecting the least work budget under which World
plans the sealed transaction and passes its undo check. The wall is a
serpentine over all 32 rows of a 32-tile chunk, with the ground painted
under it in the same transaction:

| Chunk file before | After | Load options | Pieces | Least work | Of 4 GiB | Open and dry run |
| ---: | ---: | --- | ---: | ---: | ---: | ---: |
| 950,118 bytes | 1,040,597 bytes | the editor's (`prototype_load_options`, 1 MiB per document) | 1,024 | 2,044,723,200 bytes | 47.6 % | 4.0 to 6.0 s |
| 67,095,068 bytes | | World's defaults (64 MiB per document) | 4 | 768 MiB | 18.75 % | 3.8 s |
| 67,094,708 bytes | | World's defaults | 8 | 1,280 MiB | 31.25 % | 4.7 s |
| 67,093,988 bytes | | World's defaults | 16 | 2,304 MiB | 56.25 % | 7.0 s |

The first row is the cap's worst case in every editor session (the
desktop and the sandbox runner, and so the MCP editing server, open
worlds with `prototype_load_options`): 47.6 % of the limit, a margin of
more than two. A test (`the_measured_worst_case_fits_with_margin`) builds
that chunk and checks that the road fits within half of the limit, undo
check included, and another that 1,056 pieces are refused whole.

The other rows are for an engine opened with World's own load options,
which no editor front end does: each piece in a chunk near World's 64
MiB document limit costs about 128 MiB, so about 30 fit. Past that World
refuses the prepared transaction (tx.limit, world.refused here) before
anything is written: the road is still refused whole. As ADR 0018 found
for removals, a cap low enough to stay clear there would cut every road
in every world the editor can open to guard a load the editor never
uses, so the cap is measured against the editor's own bound. Should a
front end ever load larger documents, it must be measured again.

So the three caps on object operations are: `place_objects` 64 (ADR
0009), `remove_objects` 1,024 (ADR 0018), and a road's walls 1,024.

## The refusal order

ADR 0019's order, with the wall's rules added; no refusal code is new.

1. The road's own rules (input.invalid, input.budget), unchanged.
2. The style: no style of that name, and now also a wall piece the
   catalog no longer grants (grant.missing, naming the mask).
3. The seed (input.invalid).
4. A radius of 0 recorded for a style with walls (input.invalid), then
   `by_terrain` and `check_walkable` against the style and the profile.
5. A point outside the active view (scope.outside_view).
6. The heights (input.invalid, grant.missing).
7. The corridor's cap (input.budget).
8. **The wall's cap**: more than 1,024 pieces placed and re-oriented
   (input.budget, naming the counts).
9. With `check_walkable`, graded cells that are not 4-connected
   (target.unsupported).
10. A height that would stack past 32 bits (target.unsupported).
11. With `check_walkable`, the slope (target.unsupported).
12. Nothing to change: no ground cell, no height, no piece placed and
    none re-oriented (change.none).

Then, as for every edit, a stale `expected` is revision.stale, a uid
source that cannot supply unused uids is uid.unavailable, and World's
refusal of the prepared transaction is world.refused.

## Warnings and replies

- **The occupied-tile warning** comes first, as a stamp's does (ADR
  0009): "Warning: 1 of the 4 new wall pieces lands on a tile that
  already holds an object; each is added on top." It counts pieces whose
  tile holds a top-level object that is not one of the style's pieces
  (those tiles are skipped). It never refuses: the format stacks objects.
- **A note for re-oriented pieces** follows it (decision 8): "Re-orients 2
  existing wall pieces of this style at or beside the wall's ends to join it,
  keeping their uid, fields and inventory: (9, 6), (15, 6)." Re-oriented
  pieces are listed apart from placed ones: they are not in
  `applied.placed` or the step origin's uids.
- **A note for skipped tiles** follows: "1 wall tile already holds a
  piece of this style and gets no new one."
- Then the notes every insertion gets, at most eight described, as for a
  stamp.
- **The step origin** keeps the pieces' uids in insertion order
  (`StepOrigin::placed_objects`, now for `draw_road` as for
  `place_objects`; empty for a road without walls), as ADR 0013 kept it
  for stamps.
- **`applied.placed`** in the sandbox and MCP replies is that list, as for
  a stamp; it is `null` for a road that places no piece, as before.
- A published road leaves the selection as it is, as a stamp does.
- **The preview** (`Session::draw_road_changes`) now also returns the
  pieces (tile, mask, prototype), the re-oriented pieces (tile, stack
  index, uid, prototype before and after, new mask), the skipped and the
  occupied counts,
  from the same plan as the dispatch. Its pieces have no uids: they are
  drawn when the road is dispatched, as for a stamp.

## Implementation decisions (this pull request, not the owner's)

These were chosen by the implementing agent; the owner can revisit any of
them before the kind is released.

- **Walls on the centre line only**, and no `placement` member (above).
- **Every mask 1 to 15 required, 0 refused.** A fallback rule for a
  missing mask (a straight piece for an end, say) would be one more
  frozen rule; a table that names all fifteen is explicit, and authors
  may map many masks to one prototype.
- **Adjacency, not line order**, decides the mask, so a road doubling back
  beside itself makes a thick wall; this is the reading of "a sides mask
  over the stroke's own wall cells".
- **An existing neighbour joins the new end piece wherever it is**,
  outside the view too: the point of joining is a wall continued across a
  window border, and reading a neighbour changes nothing there. Only
  writing it is limited to the view (decision 8).
- **The cap counts placed and re-oriented pieces**, not wall tiles:
  skipped tiles cost nothing in the transaction.
- **The canonical end of a segment** is the smaller point in `[x, y]`
  order (review fix): without it, the x-first tie rule depended on the
  drawing direction, and a diagonal redrawn backwards laid a second
  staircase beside the first.
- **A re-oriented piece keeps its fields**; the new prototype's defaults
  are not written, since World's `set` changes only the members it names.
- **Pieces in increasing `[x, y]` order**, as the ground and height cells
  are, rather than in line order.
- **A ground and heights plan without walls is unchanged byte for byte**,
  so no recorded `draw_road` of a style without walls prepares anything
  different.

## What remains: the apex of a V

Where a road turns back on a diagonal, as at the apex of a V (`(10, 10)`,
`(13, 13)`, `(16, 10)`), the first leg reaches the apex along y and the
second leaves it along x (both traced from their smaller end), so the
four tiles `(13, 12)`, `(14, 12)`, `(13, 13)` and `(14, 13)` are all wall
tiles: a filled 2 × 2 block whose upper tiles get T masks (14) and whose
lower ones get corners. This follows from judging masks by adjacency
and is pinned by a test (`a_v_apex_is_a_pinned_two_by_two_block`). An
art set reads it as a thickened joint. Avoiding it would take a rule that
looks across segments (for example dropping a tile whose removal keeps
the line 4-connected), which this pull request does not add.

## Not decided here

Re-orienting existing pieces other than those at or beside the ends (decision
8 allows only those), clearing the corridor's objects before a road, walls along the
corridor's edges, and the desktop's style picker (pull request 11).
