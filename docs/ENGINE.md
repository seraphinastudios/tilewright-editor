# Editing engine

Every editing front end (the desktop app today; a command line and MCP
editing tools later, issue #57) drives one engine: `Session` in the
`tilewright-editor-ui` crate. The engine has no SDL, GPU, font, layout or
direct file access. A front end builds `Action`s, calls `Session::dispatch`,
and reads the result back; it adds no editing logic of its own and cannot
bypass anything the desktop app enforces. See
[ADR 0002](../decisions/0002-one-editing-engine.md).

## What the engine owns

- **Preparation and publication.** Every edit is one World transaction,
  prepared against the revision its author observed and limited by the
  catalog's grants and active view. `Session::dispatch` prepares an edit,
  Undo or Redo and publishes it in the same call, after retaining its
  inverse in the recovery store; a stroke or a fill is still one
  transaction and one undo step. A refused action leaves nothing behind.
  An edit that would change no file is refused with change.none. The
  catalog and source are checked again right before publication, so one
  that changed since preparation refuses before anything is retained.
  Only an uncertain publication leaves anything behind: it blocks the
  session and keeps the change it tried to publish for inspection
  ([ADR 0013](../decisions/0013-no-review-step.md)).
- **Checks and dry runs.** `Session::dispatch_checked(action, recovery,
  check)` runs `check` on the `Prepared` change (its transaction, notes,
  catalog and resources) after preparation and before anything is
  retained; a refusal from `check` refuses the action and publishes
  nothing. The desktop refuses a change it cannot draw at its view this
  way; an edit that changes nothing is refused with change.none before
  `check` runs. `Session::dry_run(action, inspect)` prepares an edit, Undo
  or Redo exactly as a dispatch would, refuses it as a dispatch would
  before publication (change.none included), hands the `Prepared` change
  to `inspect` and drops it: nothing is retained or published, and the
  World, History, selection, status and notes stay as they were. As in a
  dispatch, a placement draws its uids and the frame generation moves, so
  a selection made for an earlier frame is stale. It is for tests and
  tools.
- **Notes and warnings.** `Session::notes` gives the notes and warnings of
  the last change a dispatch published, judged against the World before
  it: a note for every object it adds, a warning for every object it
  removes that something still names, and so on. They never refuse
  anything; Undo reverses the change. They stay until the next published
  edit, Undo or Redo replaces them: a selection or a refused action
  leaves them. The desktop shows them in its status panel, and the
  sandbox runner returns them in its `warnings` member.
- **No review gate.** The engine builds no review text and refuses
  nothing for one: the review gate of
  [ADR 0002](../decisions/0002-one-editing-engine.md) is superseded by
  ADR 0013, since maps and content live in a versioned copy whose
  difference a person reviews afterwards.
- **The actor.** `Session::new` takes an `Actor`, the `actor` of every
  transaction the session prepares: non-empty, at most 256 characters (the
  transaction format's limit) of printable ASCII (U+0020 to U+007E), not
  starting or ending with a space, so no control, invisible, combining or
  right-to-left character can hide in it or change how it reads; for example
  `editor:prototype` (the desktop app), `human:<login>` or `agent:<client>`.
  A redo replays the published edit with its actor. An undo replays World's
  inverse of it, which records no actor. Transaction text alone therefore
  does not attribute every step: the applied steps below record the actor
  of each step themselves.
- **Applied steps.** `Session::applied_steps` reads History's undo stack,
  oldest first (`History::applied` is the same list without the engine's
  part): for each published edit its sealed forward transaction, exactly as
  published, the revisions before and after it, and, when this session
  prepared it, its origin: the edit `Action` as dispatched, the actor in
  force and, for `Place`, the uid it assigned (for `PlaceObjects` and
  `ScatterObjects`, the uids, `StepOrigin::placed_objects`). An undone step leaves the
  list (it moves to the redo stack with its origin); a redone one returns
  with its original Action; a refused edit, including one that would
  change nothing, and undo and redo transactions themselves are never steps. Steps of a
  History the session was built with have no origin. Reading them changes
  nothing: what is published, the recovery records and every other
  behaviour stay as they were. The sandbox runner's `edit` reply reads
  the uid a placement assigned from them ([docs/SANDBOX.md](SANDBOX.md)).
  The kept origins add memory that History's 64 MiB byte budget
  does not count: one Action per undo and redo entry, so at most
  `MAX_HISTORY` (1,024, the bound on undo and redo together) times the
  largest Action. That is a stroke of 4,096 cells (about 64 KiB) or a
  field value within the engine's 64 KiB encoded budget (a few times that
  in memory): roughly 64 MiB for maximal strokes and a few hundred MiB at
  worst for maximal field values.

Questions that need no editing session (what a world holds, one tile, the
catalog, lint findings, a picture of a region) are answered by the read-only
commands of [docs/CLI.md](CLI.md) and the MCP server's observe tools of
[docs/MCP.md](MCP.md), which build no `Session` at all.

The front end owns everything else: layout and drawing, input, the frame
selection, the recovery store it passes to `dispatch` and the recovery
descriptor it reports back with `Session::set_recovery_descriptor`.

## Addressing

Every edit action names its target by uid, plane, layer, grid and plane
coordinates, never by the frame selection: `Move`, `SetField`, `Remove`,
`SetPortal`, `Reorder`, `SetSubLayer` and `SetLook` by uid; `Paint`, `PaintStroke`, `FillTerrain`,
`ScatterTerrain`, `AdjustHeights`, `FlattenHeights`, `RampHeights` and
`CliffHeights` (their two points), `PaintZones`, `RemoveObjects`, `Place` and
`PlaceObjects` (its anchor tile and each object's offset) and `ScatterObjects` by plane tile; zone and anchor actions by plane and id. `Select` and
`ClearSelection` only change what the desktop app highlights; a published
placement selects the new object. A turned desktop view
([ADR 0022](../decisions/0022-facings.md)) changes none of this: the
preview turns the plane only to draw it, and every action keeps plane
tiles. Nor does animation playback
([ADR 0023](../decisions/0023-animation.md)): the view clock is view state
only, and no action reads or writes it.

`Place { plane, layer, x, y, proto, facing, look, expected }` places one object.
With `facing`, the prototype's catalog `facing` member must offer the value
(a value in its `order` or mapped to art; input.invalid otherwise), and the
member's field is written with it in the same `object.insert`, in place of
any grant default for the field, so the placement stays one change and one
undo step ([ADR 0022](../decisions/0022-facings.md)). `None` writes the
grant's defaults only, as before. With `look`, a mix or a variant that the
World's prototype has (input.invalid otherwise), the object's `mix` or
`variant` is written in the same insert; `None` writes neither, which is
the mix `default` ([ADR 0025](../decisions/0025-looks.md)).

`SetLook { uid, look, expected }` changes the look of a placed object, and
with `None` removes its `mix` or `variant`. It is one transaction that
tests the prototype and the stored member. It checks, in this order:
target.unknown for an unknown uid; the prototype in `editing.objects`, or
grant.missing; an object placed (else target.unsupported) in the active
view (else scope.outside_view), as for `Remove`; input.invalid for a
prototype without variants or a look it does not have; revision.stale; then
change.none for the look it has. World picks the variant of a mix by the
object's layer and tile, so a `Move` can change what an object looks like.

Per-prototype object grants (`editing.objects`: moving, fields, deletion,
placement, draw order and portals of objects), terrain and zone painting, height
adjustments, and anchor creation and moves apply only in the catalog's active view: its plane,
spatial layer and tile bounds. The active view starts at the catalog's `view.bounds`; in the desktop it is
the moving view window, the window of the same size that the camera is over
([ADR 0011](../decisions/0011-view-window-and-edit-area.md)). Every change is
prepared only while the active view lies in the catalog's edit area
(`editing.area`: by default the catalog's `view.bounds`, or `"plane"`, or a
larger rectangle); otherwise the action is refused with scope.outside_view
("outside the edit area"), and only selection, Undo, Redo and
Reopen work. The area decides which views may prepare changes, not which
targets a change reaches: the grants below that are not bounded by the view
are unchanged. The sandbox's view is always the catalog's. Zone management and anchor deletion apply to
the view's plane, whatever the bounds. Per-prototype object grants cover
placed objects only; an object carried in an inventory is refused with the
code target.unsupported.

Every action reasons about an object by its head tile, its `at`: whether
it is in the view, where a move puts it, what an erase or removal matches.
A catalog `footprint` changes how the preview draws, sorts and picks an
object, not what the editing tools do with it
([ADR 0021](../decisions/0021-sprite-display.md)). Footprint-aware tools
are a later choice.

Per-uid grants (`movable_uids` and `fields`) are not bounded by the view's
tiles. A per-uid field edit applies to its object wherever it is. A per-uid
move still needs a placed (not carried) object in the active plane and
spatial layer, and a destination inside the view.

## Field values

`SetField { uid, field, value, expected }` prepares one World `set` of the
object's `fields` member. When the object stores the field, the `set`
expects the stored value in World's canonical form of its source:
comments and whitespace dropped and strings re-escaped, but each number
spelled as the source spells it and each object's members in source order.
World compares an expectation by kind and that canonical text, so a value
the model holds as the number 2 may be written `2`, `2.0` or `2e0`, and
only its own spelling matches. When the object does not store the field,
the `set` adds the member without an expectation; an object with no
`fields` member at all gets one, after a `test` that it is still absent.
A stored list or object whose canonical text exceeds 64 KiB, or a stored
value that would make the one-line transaction exceed the toolkit's syntax
limits, is refused with input.budget.

The new value is the action's `value`, a serde_json value, written in
compact JSON as serde_json encodes it: object keys in sorted order, each
integer as an integer, and every other number as a 64-bit float. A number
draft in the desktop inspector gives a float, so `2` is written `2.0`,
`2.5` as `2.5` and `1e3` as `1000.0`; an integer draft gives an integer.
Values from the sandbox runner's and the MCP editing server's `set_field`
are decoded into the same form, so `2.50` is written `2.5`, `1e3` as `1000.0` and `{"b": 1, "a": 2}`
as `{"a":2,"b":1}`, while `2` stays `2`.

## Fill and replace

`FillTerrain { plane, layer, grid, x, y, proto, contiguous, by_terrain,
expected }` records a fill as it was meant, not its cells. When it is prepared, the
engine works the cells out from the committed World
(`tilewright_editor_ui::fill::region`):

- The start tile `x, y` must be a tile of the active view (its plane, spatial
  layer and bounds). Its value on ground grid `grid` is the value matched; a
  tile with no terrain on that grid (an empty cell, or one of a chunk that
  does not exist) matches tiles with no terrain.
- With `contiguous` (fill): the tiles reachable from the start tile through
  edge neighbours (x ± 1 or y ± 1; diagonal tiles are not neighbours) that
  hold the matched value, never stepping outside the view, so an area that
  joins only outside the view is two areas.
- Without (replace): every tile of the view that holds the matched value.

The cells are a set, ordered by x, then y, the order of a stroke's cells, so
the result depends only on the World and the view, never on the order cells
are visited in. They then go through the brush stroke's planner unchanged:
the stroke rule (at least one, at most the 4,096-cell cap, distinct and
ordered; a view holds at most 4,096 cells, so a fill always fits, but the
rule is still checked), the terrain grant and view checks, one
`terrain.set` setting `proto` with each cell expecting its committed value
(`null` for no terrain) and cells already holding `proto` left out. A fill
of an area that already holds `proto` is refused with the code change.none. Filling a region of
a chunk that does not exist creates it, as a stroke there does.

The start tile is checked first, exactly as a one-cell `Paint` there: an
ungranted grid or value is refused with the code grant.missing wherever
the tile is, a tile outside the view with scope.outside_view, and a stale
revision with revision.stale. No refusal code is new. Because the cells are expanded
from the committed World each time, a recorded fill prepared again on the
same World under the same active view gives the same transaction byte for
byte (and under another actor, all but the actor), and one whose covered
cells changed since is refused by World's per-cell `expect`, or differs, and
is not applied. The active view is an input of a fill as much as the World:
under a catalog with other view bounds, the same fill on the same World
can cover other cells, and then it prepares another change.

`Session::fill_changes` answers, for a `FillTerrain`, the cells dispatching
it would change now, from the same code; it prepares nothing. The desktop's
hover preview uses it.

With `by_terrain`, the region matches the start cell's terrain rather
than its raw value ([By terrain](#by-terrain)).

A fill or replace whose `proto` is `None` erases its region
([Erase](#erase)). The region is worked out exactly as above, from the
start cell's value, so an erase from an empty start cell covers only empty
cells and changes nothing.

## Erase

`Paint`, `PaintStroke` and `FillTerrain` take `proto: Option<String>`.
`None` writes the empty value, no terrain, into ground grid `grid`
([ADR 0014](../decisions/0014-erase.md)). A road finishes as a
`PaintStroke`, so with no terrain it erases along its corridor. Nothing
else about the kinds changes: a `Some` value is planned and refused
exactly as before.

- **The grant.** Erasing needs the grid's own flag in the catalog,
  `editing.terrain[].erase: true` (`EditingCapabilities::terrain_erase`);
  `false` or absent grants nothing, and a value in `values` never grants
  erasing. An erase without the flag is refused with grant.missing,
  checked before the view as for a value; outside the view with
  scope.outside_view; a stale revision with revision.stale. No refusal
  code is new.
- **The plan.** The same planner as a value: one `terrain.set` in which
  each cell is `"value": null` and expects its committed value. Cells that
  already hold no terrain on the grid, and cells of chunks that do not
  exist, are always left out, for a one-cell `Paint` too, so an erase
  never writes into, and so never creates, a chunk. An erase that changes
  no cell is refused with change.none. `Session::stroke_changes` and
  `Session::fill_changes` answer for an erase from the same code, so the
  preview and the prepared transaction cannot differ, and a recorded erase
  prepared again on the same World gives the same transaction byte for
  byte.
- **One grid.** An erase changes only its own grid. On the terrain layer of
  the profile's transitions it removes the painted terrain; on a grid
  transitions draw into it removes the hand-placed tile there ("Clear
  override"), so the transition's tile shows again. An erased terrain tile
  draws no edges: World's resolver skips a tile with no terrain for both
  inside and outside transitions.
- **Chunks.** World deletes a chunk a change leaves wholly empty: no terrain
  on any grid, every height 0, no zones and no objects. An erase usually
  leaves its chunk, since heights, zones or objects remain. Undo restores a
  deleted chunk exactly, as it restores every erased value.
- **Notes** (`Session::notes`, never refusals), read over the active view
  of the committed and the prepared World: after an erase on the
  transitions' terrain layer, one per grid transitions draw into, counting
  the erased tiles that still hold a hand-placed tile there, which stays
  drawn ("Erase: 2 erased tiles of terrain layer floor still hold
  hand-placed tiles on grid edge, which stay drawn; erase them on edge to
  clear them."; when the catalog does not grant erase on that grid, the
  note says instead that clearing them needs that grant); and after any erase that deletes chunks, how many
  ("Deletes 1 map chunk the erase leaves wholly empty (no terrain, every
  height 0, no zones and no objects); Undo restores it.").

## By terrain

`PaintStroke` and `FillTerrain` take `by_terrain: bool`: match a terrain
rather than a raw value ([ADR 0016](../decisions/0016-by-terrain.md)).
`false` is the kind as it always was. A value's terrain is the terrain of
the profile's transitions whose `protos` hold it (World FORMAT.md, section
13); the empty value and a stray prototype, one no terrain holds, have
none. The rules are part of what a recorded step with the member means:

- **Brush.** When `proto` is a terrain's first prototype, covered cells
  whose value is already of that terrain are left out, so their variants
  survive; every other cell is planned as without the member. When `proto`
  is a variant, a value in no terrain or `None` (an erase), the member
  changes nothing for the stroke: a variant row still places its variant,
  and a brush erase erases variants too.
- **Fill and replace.** When the start cell's value has terrain `T`, the
  region ([Fill and replace](#fill-and-replace)) matches every cell whose
  value has terrain `T`, variants included, so a fill closes the holes
  variants left and a replace reaches them. A start cell with no terrain,
  or with a stray prototype, matches its raw value as without the member.
  The region then goes through the stroke planner, which leaves out cells
  already holding `proto`, and the brush's rule: when `proto` is a
  terrain's first prototype, the region's cells already of that terrain
  are left out, so their variants survive. Filling `T`'s own region with
  `T`'s first prototype therefore changes nothing and is refused with
  change.none ("every cell of the region already holds this terrain").
  With a variant, a value in no terrain or `None` nothing more is left
  out, so a fill or replace erase erases the whole terrain region,
  variants included.
- **Refusals.** The member is refused with input.invalid when the profile
  has no transitions or `grid` is not their terrain layer: for a stroke
  after the stroke rule and before the grant and the view, for a fill
  before its start cell. No refusal code is new.
- **The same code.** `Session::stroke_changes` (with
  `Stroke::set_by_terrain`, fixed at the press) and `Session::fill_changes`
  plan with the dispatch's code, so the preview and the prepared
  transaction cannot differ. A recorded step prepared again on the same
  World gives the same transaction byte for byte. The transitions document
  is part of the World: a step prepared after it changed may match other
  cells, and is then reported as diverged or refused by its per-cell
  `expect`.

`ScatterTerrain`, and so a road painted with a scatter palette, does not
take the member. The desktop sets it through its Match by terrain toggle
(G), on by default on the terrain layer
([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#matching-by-terrain)). Over
the Action JSON form and MCP it is opt-in ([docs/SANDBOX.md](SANDBOX.md)).

## Scatter

`ScatterTerrain { plane, layer, grid, cells, palette, seed, expected }`
records a scatter brush gesture as it was meant: the covered cells, the
name of a catalog palette (`editing.palettes`, see
[the prototype guide](OFFLINE-PROTOTYPE.md#scatter-palettes)) and a seed
from 0 to 2^32 − 1. When it is prepared, the engine reads the palette from
the catalog and gives each cell one of its values, drawn by weight
(`tilewright_editor_ui::scatter`). The cells go through the stroke rule (at
least one, at most 4,096, distinct and ordered) and the view check; the
result is one `terrain.set` in which each cell expects its committed value
and cells that already hold their drawn value are left out, as a stroke
leaves out cells that hold its terrain. A scatter that would change no cell
is refused with change.none. A palette name the catalog does not have, or a
palette of another grid, is refused with grant.missing (checked before the
view, as for a paint); a cell outside the view with scope.outside_view; a
stale revision with revision.stale. No refusal code is new.

### The draw (frozen)

A cell's value depends only on the seed, the spatial layer and the cell,
never on the other cells of the stroke or their order. A replay, or a
stroke that overlaps another with the same seed, gives a cell the same
value. Only integer arithmetic is used, so every platform agrees. With
wrapping 64-bit unsigned arithmetic:

1. `mix(z)`: `z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9`;
   `z = (z ^ (z >> 27)) * 0x94d049bb133111eb`; the result is `z ^ (z >> 31)`
   (the SplitMix64 output function).
2. With `G = 0x9e3779b97f4a7c15`: `h = mix(seed + G)`, then for each word
   `w` of `layer`, `x`, `y` in that order (two's complement, the layer
   sign-extended to 64 bits), `h = mix((h ^ w) + G)`.
3. With `total` the sum of the palette's weights (at most 32 × 10,000):
   `r = ((h >> 32) * total) >> 32`, so `0 ≤ r < total`. Take the palette's
   values in increasing byte order of their ids, adding up their weights;
   the cell's value is the first value whose running sum exceeds `r`.

This definition is part of what a recorded `scatter_terrain` step means.
It is frozen for this action kind: a different draw needs a new kind. The
tests pin it with golden values computed by a separate implementation of
the text above (`crates/tilewright-editor-ui/src/scatter.rs` and
`tests/scatter.rs`). For example, seed 0 on layer 0 at cell (0, 0) draws
`h = 0x2130748aaac80268`.

The palette is named, not copied into the action. The same scatter
dispatched under a catalog whose palette of that name has other values or
weights may draw other values for its cells; it then prepares another
transaction. It may also draw the same values: scaling every weight of a
palette by the same factor (3 and 1 to 6 and 2) changes no draw at all,
and a small stroke can draw the same values under other weights by
chance.

The desktop draws a fresh seed for each scatter stroke from the session's
uid source when the stroke begins (`Session::draw_seed`: the operating
system's random source, or the deterministic source tests and the scripted
demonstration install), so the live preview, the release and a replay all
use the recorded seed. `Session::stroke_changes` answers for a scatter
stroke too.

## Raise and lower

`AdjustHeights { plane, layer, cells, amount, walkable, expected }` records a raise
(`amount > 0`) or a lower (`amount < 0`) as it was meant: the covered cells
and a flat amount, not the heights it writes. It needs the catalog's
`editing.heights {min, max}` range (see
[the prototype guide](OFFLINE-PROTOTYPE.md#height-range)). When it is
prepared, the engine (`tilewright_editor_ui::sculpt`), in this order:

1. checks the stroke rule (1 to 4,096 cells, distinct and ordered:
   input.budget, input.invalid) and the amount (not 0: input.invalid;
   at most 1,024 either way: input.budget);
2. refuses without the range (grant.missing, checked before the view, as
   for a paint) and for a cell outside the active view
   (scope.outside_view);
3. leaves out cells of chunks that do not exist: a height is the ground's,
   and writing one there would create a chunk that holds only heights;
4. for each other cell of height `h` (in 64-bit integers, so no stored
   height or amount can overflow):
   - at or beyond the end the amount moves toward (`h >= max` for a
     raise, `h <= min` for a lower): left out, like a cell exactly at that
     end;
   - beyond the other end, and still outside the range after moving by the
     amount (`h + amount < min` for a raise, `> max` for a lower): the whole
     action is refused with target.unsupported, and the message names the
     cell, its height and the amount it needs, or, when that is more than
     1,024, says this tool cannot bring the cell in (a
     [flatten](#flatten) can);
   - otherwise: `clamp(h + amount, min, max)`. A cell beyond the other end
     thus moves into the range by at most the amount, never further and
     never away from it;
5. refuses with target.unsupported a new height that would stack past 32
   bits on its layer (`layer × layer_height + height`, as the preview draws
   it); only a very far layer can reach this;
6. refuses with change.none when no cell is left, and the message counts
   the covered cells at or beyond the end the amount moves toward ("at or
   above the top", "at or below the bottom") and those in chunks that do
   not exist (painting terrain creates them).

The result is one `terrain.set` on the `height` grid in which each cell
expects its committed height (0 in a chunk without a height grid, which
World then creates; World removes it again when all its heights return to
0). No refusal code is new. The amount applies once per cell however often
a brush passes over it: a stroke's cells are a set. The rule above is part
of what a recorded `adjust_heights` step means and is frozen for that kind;
a different rule (a falloff, or a flatten) needs a new kind. With
`walkable` (false when absent, as every step recorded before it was) the
result is then [kept walkable](#keep-walkable); without it, it is exactly
the rule above.

The range is named by the grant, not copied into the action. The same
adjustment dispatched under another range can stop at another end and
then prepares another transaction. When no cell reaches either end the
heights, and the transaction, are the same.
`tilewright_editor_ui::sculpt::plan` answers which cells an adjustment
would change, from the same code, and the desktop's
[Sculpt mode](OFFLINE-PROTOTYPE.md#sculpt-mode) marks them while a stroke is
dragged (`Session::stroke_changes`) and releases the stroke as one
`AdjustHeights` by its signed step.

## Flatten

`FlattenHeights { plane, layer, cells, target, walkable, expected }` records a
flatten as it was meant: the covered cells and the height to set them to,
not the heights it writes. The target is recorded; the engine never
samples it (the desktop reads it from the tile under the pointer when a
stroke starts). It needs the catalog's `editing.heights` range, and the
range must hold the target. When it is prepared, the engine
(`tilewright_editor_ui::sculpt::flatten_plan`), in this order:

1. checks the stroke rule (input.budget, input.invalid, as for a raise)
   and the target (at most 1,024 either way: input.budget);
2. refuses without the range, and for a target the range does not hold
   (grant.missing, with a message naming the target and the range; both
   before the view), and for a cell outside the active view
   (scope.outside_view);
3. leaves out cells of chunks that do not exist, as a raise does, and
   cells already at the target;
4. sets every other cell to the target, wherever it was, inside the range
   or outside it by any distance: the target is in the range, so the
   result is too. This is how a tile more than 1,024 outside the range,
   which no raise or lower can move, is brought back;
5. refuses with target.unsupported a target that would stack past 32 bits
   on its layer, as a raise does;
6. refuses with change.none when no cell is left, and the message counts
   the covered cells already at the target and those in chunks that do not
   exist.

The result is one `terrain.set` on the `height` grid in which each cell
expects its committed height, as for a raise (World creates a missing
height grid, and removes it when every height of the chunk returns to 0;
undo restores it). There is no bound on how far one cell moves: the target
and the range are bounded, and nothing subtracts heights. No refusal code
is new. This rule is part of what a recorded `flatten_heights` step means
and is frozen for that kind ([ADR 0007](../decisions/0007-flatten-heights.md)).
Under any range that still holds the target, the same world gives the
same transaction; under one that does not, it is refused with the
engine's grant.missing. `flatten_plan` answers which cells a flatten
would change, from the same code, and the desktop's [Sculpt mode](OFFLINE-PROTOTYPE.md#sculpt-mode) Flatten
tool marks them while a stroke is dragged and releases the stroke as one
`FlattenHeights` to the height it read under the press
(`sculpt::flatten_target`, on the committed World).

## Smooth

`SmoothHeights { plane, layer, cells, kernel, walkable, expected }` records a smooth
as it was meant: the covered cells and the version of the averaging rule,
not the heights it writes. Only kernel 1 exists; it is frozen, and a
different rule would be a new version
([ADR 0008](../decisions/0008-smooth-heights.md)). It needs the catalog's
`editing.heights` range. When it is prepared, the engine
(`tilewright_editor_ui::sculpt::smooth_plan`), in this order:

1. checks the stroke rule (input.budget, input.invalid, as for a raise)
   and the kernel (any version but 1: input.invalid, "unknown smooth
   kernel 2; this editor knows kernel 1");
2. refuses without the range (grant.missing) and for a cell outside the
   active view (scope.outside_view);
3. leaves out cells of chunks that do not exist, as a raise does;
4. computes every other cell's new height from committed heights only
   (never another cell's new one, so the stroke's order and extent do not
   change any cell's result), with kernel 1:
   - every height read, the cell's own `s` included, is clamped into the
     range: `h = clamp(s)`;
   - the 24 cells `(x + dx, y + dy)` with `dx` and `dy` from −2 to 2 on
     the same plane and layer are read when they are inside the active
     view and their chunk exists (a chunk without a height grid reads 0);
     any other is left out of both the sum and the weight. Cells outside
     the stroke are read like any other;
   - weights: the cell `(dx, dy)` away weighs `b(dx) × b(dy)` with `b` =
     1, 4, 6, 4, 1 for −2 to 2, so the cell itself 36, its edge neighbours
     24, its diagonal ones 16, and 256 in all; `D` is the sum of
     `weight × (clamp(t) − h)` over the read cells, and `W` is 36 plus
     their weights (36 to 256);
   - `q = ⌊|D| / W⌋`, plus 1 when `2 × (|D| − q × W) > W` (the nearest
     integer, an exact half toward zero); the new height is `h + q`, or
     `h − q` when `D < 0`;

   so the new height is the weighted mean of the clamped heights read,
   rounded to the nearest integer with a half going toward the cell's own
   height. It always lies between the smallest and largest clamped height
   read, so in the range, and a cell outside the range is brought in. A
   cell whose new height equals its stored one is left out ("already
   even");
5. refuses with target.unsupported a new height that would stack past 32
   bits on its layer, as a raise does;
6. refuses with change.none when no cell is left, and the message counts
   the covered cells already even and those in chunks that do not exist.

| What | Kernel 1 |
|---|---|
| Neighbourhood | the 5 × 5 tiles centred on the cell, same plane and layer |
| Weights | `b(dx) × b(dy)`, `b` = 1, 4, 6, 4, 1: cell 36, edge 24, diagonal 16, two away 6, 4 or 1 (256 in all) |
| Read | committed heights, clamped into the range, inside the active view, in chunks that exist |
| Not read | a cell outside the view or in a missing chunk: out of sum and weight |
| Rounding | nearest integer; an exact half toward the cell's own height |
| Range | never written outside; a cell outside it is brought in |
| Arithmetic | 64-bit integers; nothing can overflow |

The result is one `terrain.set` on the `height` grid in which each changed
cell expects its committed height, as for a raise. Cells that are read but
not written are not in it: publication refuses with source.changed when
anything in the World on disk differs from the World the change was
prepared on, which covers them, one tile away or two. The kernel never
inverts a pattern, and repeated strokes came to rest in every case
searched (ADR 0008): a cell is "already
even" when its height is within half a unit of the weighted mean it reads.
What decides rest is how sharply the slope bends, not how large a step
is: an even slope of any steepness is kept where all 25 cells are read.
Within two tiles of the view's edge or a missing chunk the mean is
one-sided, so one stroke pulls a slope's end there toward the inside, and
repeated strokes carry that further in: with whole-view strokes, a slope of 4 across a 16-wide view rests after 10 strokes at 10, 10, 11,
13, 16, 20, …, 44, 47, 49, 50, 50 (each end moved by 10), and across the
sample's 8-wide view at 10, 10, 11, 13, 15, 17, 18, 18 (its relief from 28
down to 8). A stroke whose cells all stay more than two tiles from the view's
edge (and from missing chunks) keeps an even slope exactly. A raise of 8
smoothed becomes 0, 2, 6, 8 after one stroke and 0, 1, 3, 5, 7, 8 after
the second, and then rests (in the sample's 8 × 6 view, and in a 16 × 16
one); a straight step of 2 becomes 0, 1, 1, 2 and a step of 1 is already
even ([ADR 0008](../decisions/0008-smooth-heights.md)
has the measurements). Because the view decides which cells are read along
its edges, a covered cell within two tiles of the view's edge depends on
where the view ends: the same smooth dispatched under a catalog whose
view reads other cells prepares another transaction, as a raise does under
another range; under the same view, or one that differs only more than two
tiles from every covered cell, it prepares the same one. `smooth_plan`
answers which cells a smooth would change, from the same code, and the
desktop's
[Sculpt mode](OFFLINE-PROTOTYPE.md#sculpt-mode) Smooth tool marks them
while a stroke is dragged and releases the stroke as one
`SmoothHeights` with kernel 1.

## Keep walkable

`walkable` on `AdjustHeights`, `FlattenHeights` and `SmoothHeights`
(`false` by default, and on every step recorded before it existed) keeps
the edit walkable under the World profile's movement limits: World's
reference rule (FORMAT.md section 5.1), which judges each side edge
between two tiles of chunks with content on one plane and layer, a step
when the heights differ by at most `max_step`. It is part of what the
recorded step means ([ADR 0012](../decisions/0012-keep-walkable.md)). With
`walkable: false` nothing below runs and the edit is byte for byte what it
was before. With `walkable: true` the engine (`tilewright_editor_ui::walkable`),
after the tool's own rule and its checks:

1. refuses without `movement` in the profile (target.unsupported, "keep
   walkable refused: the World profile has no movement limits", checked
   after the range and before the view);
2. considers the tiles of the active view on the edit's plane and layer
   whose chunk holds content (World's `Chunk::has_content`: an object, a
   ground or zone cell, or a height other than 0), or holds a cell the
   rule changes: such a chunk may hold content afterwards even if it held
   none, so it is read as present. A missing chunk, or an empty one the
   edit does not touch, breaks every path, as it leaves its edges
   unjudged;
3. with `k = max_step`, `U` the considered tiles the edit leaves at their
   height and `d(c, u)` the 4-neighbour distance from `c` to `u` along
   changed cells (every tile of the path but `u` is one the edit changes),
   clamps each cell the rule changes into `[max over u of (h(u) − k·d),
   min over u of (h(u) + k·d)]`, met with the granted range and with the
   heights from the cell's height before to the rule's new height: an edit
   is reduced, never reversed. A raise never lowers a cell, a lower never
   raises one, and a smooth moves a cell only part of the way toward its
   smoothed height (a raise of a spike of 20 among tiles at 0 is held,
   not lowered to 4). A cell no
   tile of `U` reaches so is not bounded. The bounds are a multi-source
   search from `U` in 64-bit integers. Paths through unchanged tiles do
   not count: the edges between them are the ground's own, and counting
   them would let a cliff the edit does not touch bound cells far from it
   (a cliff of 400 would freeze every cell within 50 tiles at `max_step`
   4);
4. holds cells, leaving them at their committed height and counting them
   in `U`, and works the bounds out again, until no cell is held:
   - at once, every cell whose own unchanged side neighbours already leave
     no height it may take, then those beside it that this pins in turn;
   - of the other cells whose interval is empty, first those at a steep
     edge of the committed ground (a side neighbour more than `k` away, a
     cliff's edge): holding them can make room for the cells behind them.
     Only when there are none, every cell whose interval is empty;
   - once no interval is empty, both cells of every pair of changed side
     neighbours whose clamped heights still differ by more than `k` (where
     no tile of `U` reaches, or the rule's own result jumps). Both are
     held, never one: a 1-tile pit at 0 in ground at 10 under a 3 × 3
     raise by 8 with `max_step` 4 keeps the pit and its four side
     neighbours, and only the corners rise, to 14.

   Each round holds at least one more cell, so it ends;
5. leaves out cells the clamp leaves at their committed height, as the
   rule leaves out cells it does not change, refuses with
   target.unsupported a clamped height that would stack past 32 bits, and
   refuses with change.none when no cell is left ("keeping it walkable
   leaves no cell to change: each of the N cells the edit would change is
   held at its height").

So every judged side edge between two tiles of the view that touches a
changed cell is a step both ways, whatever the ground held before: a cliff
the edit runs into is not graded away; the cells at its edge are held and
the cells on either side are graded toward them. A flatten to 6 of a band
four tiles wide across a cliff from 0 to 12, under `max_step` 2, holds the
band's two middle columns (the cliff's edge) and moves the outer ones to 2
and 10. A raise of 8 on
flat ground with `max_step` 2 becomes a ramp, 2 on a 3 × 3 block's ring and
4 in its centre. The clamp reads nothing outside the active view, so an
edge from a changed cell on the view's edge to the tile beyond it is not
considered and may be steep, as smooth reads nothing beyond it; the view
is therefore an input, and a recorded walkable step prepared under another
view, range or `max_step` may prepare another transaction and diverge.
Whether a chunk holds content decides whether its edges are judged: an
edit that gives an empty chunk content makes its edges judged, including
edges between tiles the edit leaves alone (whose heights the clamp did
not choose), and one that empties a chunk removes them. The change's notes
(`Session::notes`) say how keeping walkable changed the rule's result ("Kept walkable (steps of at
most 2): 5 cells eased, 1 cell held at its height."). `walkable` with a `max_step` of 4,294,967,295
changes nothing: every edge is a step.

A [ramp](#ramp) has no `walkable`: its shape is its meaning, so it is
checked and refused instead of clamped (`check_walkable`,
[ADR 0015](../decisions/0015-ramp.md)). A [cliff](#cliff) has neither:
its drop is its meaning, and both would undo or refuse every cliff
([ADR 0017](../decisions/0017-cliff.md)). The clamp does not always keep a
cliff: it holds the cells at a cliff's edge only when unchanged tiles
beside the edit anchor them, or when holding them is the only way to meet
the bounds. A flatten with `walkable` in a narrow band across a cliff,
with the cliff's own cells unchanged on both sides of it, keeps the full
drop; one over every column of a cliff, with nothing beside it to anchor
the edge, grades the cliff away like any other slope.

## Ramp

`RampHeights { plane, layer, from, to, radius, from_height, to_height,
check_walkable, expected }` records a ramp as it was meant: its two points,
the corridor radius around the line between them, and the heights at its
two ends, not the heights it writes
([ADR 0015](../decisions/0015-ramp.md)). The end heights are recorded,
never sampled (how the desktop fills them is in
[OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#sculpt-mode), Sculpt mode). It needs
the catalog's `editing.heights` range, and the range must hold both end
heights. When it is prepared, the engine (`tilewright_editor_ui::ramp`,
with the corridor and axis of `tilewright_editor_ui::corridor`), in this
order:

1. checks the ramp's own input: `from` and `to` two different tiles
   (input.invalid) at most 4,096 apart along x and along y, `radius` at
   most 8, each end height at most 1,024 either way (input.budget);
2. refuses without the range, and for an end height the range does not
   hold (grant.missing, naming the height and the range; both before the
   view);
3. with `check_walkable`, refuses without `movement` in the profile
   (target.unsupported, as for `walkable`);
4. refuses a point outside the active view (scope.outside_view);
5. builds the corridor: the square of `(2 × radius + 1)` cells a side
   centred on every cell of the line from `from` to `to` (the Bresenham
   line, both ends included, the line the desktop's strokes draw), clipped
   to the active view; more than 4,096 cells in the view is refused whole
   with input.budget, never cut short;
6. keeps the corridor's cells that lie between the two ends: with `d = to
   − from`, `L² = d·d` and `t = (c − from)·d` in 128-bit integers, the
   cells with `0 ≤ t ≤ L²` (the squares past each end are left out, so a
   ramp continued from another's end never rewrites it); with
   `check_walkable`, refuses with target.unsupported cells that are not
   4-connected (radius 0 on a line that is not along an axis, which steps
   diagonally at least once: a side step cannot cross such a hop, so the
   rise across it has no side edge to check, though other hops may share a
   side, as (0, 0) and (1, 0) do on the line from (0, 0) to (3, 1); the
   message asks for a radius of at least 1, which always gives 4-connected
   cells);
   then leaves out cells of chunks that do not exist;
7. gives each cell `from_height + ⌊(2 × Δh × t + L²) / (2 × L²)⌋`, `Δh =
   to_height − from_height`: the exact height along the axis rounded to the
   nearest integer, an exact half upward, so every row across the ramp is
   level, and the same ramp drawn from the other end gives the same height
   at every tile both directions cover (the covered tiles follow the
   recorded direction, since the line does: (3, 3) to (2, 1) with radius 1
   covers (1, 3) and not (4, 1), and the reverse covers (4, 1) and not
   (1, 3));
   a height that would stack past 32 bits is refused with
   target.unsupported;
8. with `check_walkable`, refuses with target.unsupported a ramp with a
   side edge between two of its cells (step 6's cells, also those already
   at their height) that rises more than `movement.max_step`, naming the
   steepest edge, its rise, and how far apart the ends would have to be to
   pass (`⌈|Δh| / max_step⌉` tiles along x or y, which always passes);
   edges to tiles outside the ramp, its side walls, are not checked, and a
   ramp that passes is written exactly as without the check;
9. leaves out cells already at their height, and refuses with change.none
   when no cell is left, counting the cells already at their height and
   those in chunks that do not exist.

| What | Rule (frozen for `ramp_heights`) |
|---|---|
| Line | Bresenham from `from` to `to`, both included; at most 4,096 steps |
| Corridor | square of `2r + 1` around each line cell, clipped to the view, at most 4,096 cells, never truncated |
| Cells | the corridor's cells with `0 ≤ (c − from)·d ≤ L²`, in chunks that exist |
| Height | `from_height + ⌊(2·Δh·t + L²) / (2·L²)⌋`: nearest, an exact half upward |
| Check | with `check_walkable`: the cells 4-connected, and every side edge between two of them at most `max_step`, or refused; side walls exempt; nothing changed to pass |
| Arithmetic | 128-bit integers; nothing can overflow |

The result is one `terrain.set` on the `height` grid in which each cell
expects its committed height, as for a raise: one transaction, one undo
step, undone by World's exact inverse. No refusal code is new. Every
height lies between the two recorded end heights, so in the range: nothing
is clamped and nothing outside the view or the corridor is read, and the
same ramp prepares the same transaction under any range that holds both
end heights. `Session::ramp_changes` answers which cells a ramp would
change, from the same code, refused as its dispatch would be.

A ramp continued from another one's end, with `from_height` read at that
tile, joins without a step: straight on, every row across the join keeps
its slope. At a turn it is not exact: the corner tiles both ramps cover
take the second ramp's heights, and the step from such a tile to its
neighbour covered only by the first can reach about the radius times the
sum of both slopes, plus one slope step; the second ramp's check does not
read those edges, which are its side walls. Across a window border the next ramp starts on the tile
beside the previous end, in the next window, with whatever `from_height`
is recorded; the edge across the border is not read by any height rule.

## Cliff

`CliffHeights { plane, layer, from, to, radius, drop, top, bottom,
expected }` records a cliff as it was meant: its two points, the corridor
radius around the straight line between them, the side that drops, and the
heights of its two shelves, never sampled
([ADR 0017](../decisions/0017-cliff.md)). It needs the catalog's
`editing.heights` range, and the range must hold both heights. When it is
prepared, the engine (`tilewright_editor_ui::cliff`, with the corridor and
axis of `tilewright_editor_ui::corridor`, shared with the [ramp](#ramp)),
in this order:

1. checks the cliff's own input: `from` and `to` two different tiles
   (input.invalid) at most 4,096 apart along x and along y, `radius` at
   most 8 (input.budget) and at least 1 (input.invalid: with 0 there are no
   shelves, only the line's own cells, which along an axis or at 45° are
   all `top` and on other lines form a one-cell staircase that drops across
   the line only at scattered side edges), `top` and `bottom` each at most 1,024 either way
   (input.budget), and `top` above `bottom` (input.invalid);
2. refuses without the range, and for a height the range does not hold
   (grant.missing, naming the height and the range; both before the view);
3. when the profile has `movement`, refuses a drop (`top − bottom`) of at
   most `movement.max_step` with target.unsupported ("that is a step; use
   Flatten"); without `movement` any drop is drawn;
4. refuses a point outside the active view (scope.outside_view);
5. takes a ramp's cells for the same points and radius: the corridor (the
   square of `2 × radius + 1` cells a side around every cell of the
   Bresenham line, clipped to the view, refused whole past 4,096 cells and
   never cut short) kept where `0 ≤ (c − from)·d ≤ L²`, so it stops at both
   ends; then leaves out cells of chunks that do not exist;
6. gives each cell its shelf: with `cross(c) = dx·(y − from_y) − dy·(x −
   from_x)` in 128-bit integers, in plane coordinates with y growing
   downward, a negative `cross` is on the left seen from `from` looking
   toward `to` and a positive one on the right. Cells on the `drop` side
   become `bottom`; every other cell, those on the line (`cross` 0)
   included, becomes `top`. A height that would stack past 32 bits is
   refused with target.unsupported;
7. leaves out cells already at their height, and refuses with change.none
   when no cell is left, counting the cells already at their height and
   those in chunks that do not exist.

| What | Rule (frozen for `cliff_heights`) |
|---|---|
| Cells | a ramp's: the corridor's cells with `0 ≤ (c − from)·d ≤ L²`, in the view and in chunks that exist; radius 1 to 8 |
| Side | `cross(c) = dx·(y − from_y) − dy·(x − from_x)`: `< 0` left, `> 0` right, with y growing downward |
| Height | `bottom` on the `drop` side; `top` elsewhere, the line included |
| Walkable | none: no `walkable`, no `check_walkable`; a drop of at most `max_step` is refused as a step |
| Arithmetic | 128-bit integers; nothing can overflow |

For example, from (2, 1) to (6, 3), `d` = (4, 2): (3, 3) lies at `cross`
6, right; (5, 1) at −6, left; (4, 2) at 0, on the line, so `top` whichever
side drops. A cliff drawn toward growing x drops toward smaller y with
`"left"` and toward growing y with `"right"`.

The result is one `terrain.set` on the `height` grid in which each cell
expects its committed height: one transaction, one undo step, undone by
World's exact inverse. Every side edge between two covered cells on
different sides of the line drops by exactly `top − bottom`, and every
other side edge between two covered cells is level; the band's outer edges
meet the ground wherever it lies. `Session::cliff_changes` answers which
cells a cliff would change, from the same code, refused as its dispatch
would be.

A cliff continued straight on from another one's end, on the same line
with the same `drop`, `top` and `bottom`, joins exactly: the side depends
only on the line, so the two agree on the row across the joint, which the
second leaves out as already at its height. Across a window border the
next cliff starts on the tile beside the previous end. The join is exact
only for a line along x or y that crosses the border at a right angle. On
any other line each cliff's cells end on a line square to it, which meets
the border at an angle, so tiles near the border within the radius are
covered by neither (from (0, 0) to (15, 15) and then (16, 16) to (31, 31),
radius 1, leave (15, 16) and (16, 15) at their ground heights). No cliff on
that line from either window can cover them, so they must be set with
another height tool, such as Flatten. How the desktop's Cliff tool
chooses its heights is in
[OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#sculpt-mode), Sculpt mode. At a
turn the tiles both cover
take the second cliff's side, so within the radius of the joint the edge
jogs: the first line's tiles on the second's low side drop.

## Draw road

`DrawRoad { plane, layer, points, heights, style, radius, seed,
check_walkable, by_terrain, expected }` draws a road style the catalog
names (`editing.road_styles`) along recorded points as one transaction
and one undo step ([ADR 0019](../decisions/0019-draw-road.md)). The style
is named, not copied, and read from the catalog when the action is
prepared, as a scatter step's palette is. `heights` holds one height per
point when the style has heights (`null` otherwise), recorded rather than
sampled, so a road continued from another's end joins it without a step;
`radius` `null` is the style's; for a carve style the heights are the
riverbed itself (owner, 2026-12-06), so a carve continued from the bed
read at the joint joins without a step; `seed` drives the palette draws of the
centre and the bank (`null` when the style uses no palette). When it is
prepared, the engine (`tilewright_editor_ui::draw_road`, with
`corridor::band`), in this order:

1. checks the road's own input: 2 to 256 points, no point twice in a row,
   heights one per point (input.invalid), more than 256 points, a segment
   of more than 4,096 steps, a line of more than 4,096 tiles over all
   segments (`1 + Σ steps`, naming the count; it bounds the work of every
   pass below), a radius over 8, a height over 1,024 either way
   (input.budget);
2. refuses a style the catalog does not have (grant.missing);
3. refuses a missing seed for a style that uses a palette, and a seed for
   one that does not (input.invalid);
4. with `by_terrain`, refuses a grid the profile's transitions do not
   govern (input.invalid); with `check_walkable`, refuses a style without
   heights (input.invalid) and a profile without `movement`
   (target.unsupported);
5. refuses a point outside the active view (scope.outside_view);
6. refuses heights missing for a style with heights or given for one
   without (input.invalid), and a height the range does not hold
   (grant.missing, naming the point; never clamped; for a carve the
   heights are the bed);
7. builds the band: the centre is the corridor of the points with the
   radius, as for a ramp, and the bank the ring of the style's bank width
   around it (the corridor of radius + width minus the centre), both
   clipped to the active view; more than 4,096 cells of the two together
   is refused whole with input.budget;
8. with the style's `walls`, plans the wall
   ([ADR 0020](../decisions/0020-road-walls.md),
   `tilewright_editor_ui::walls`): the wall's tiles are the 4-connected
   line between consecutive points (each step one tile along x or along
   y, traced from the smaller point in `[x, y]` order so either direction
   gives the same tiles, along x when the straight line crosses a corner),
   the road's centre line, which a style with walls draws at a radius of
   at least 1 (a recorded radius of 0 is input.invalid), so every wall
   tile is a centre tile; each tile's sides mask is the sum of north 1 (y − 1), east 2
   (x + 1), south 4 (y + 1) and west 8 (x − 1) over its neighbours among
   the wall's tiles, and at the line's first and last tile also over
   neighbours that hold an existing piece of the style, wherever they are;
   a tile that already holds one of the style's pieces is skipped (it
   still counts for its neighbours); every other tile gets the table's
   prototype for its mask, in increasing `[x, y]` order; an existing piece
   of the style in the active view at the first or last tile (then
   skipped) or beside one (one outside the view is read for joining but
   never written), whose mask
   the new wall changes becomes the style's piece for its new mask, in
   place, when that is another prototype (owner, 2026-12-06), and no other
   existing piece changes; more than 1,024 pieces placed and re-oriented
   together is refused whole with input.budget, naming the counts;
9. paints: each centre cell gets the centre's value, or the value its
   palette draws for the cell from the seed ([Scatter](#scatter)), and
   each bank cell likewise from the bank; a cell already holding its value
   is left out, and with `by_terrain` so is a cell whose value is of the
   terrain whose first prototype it would get ([By terrain](#by-terrain));
10. grades the centre: each segment between consecutive points is a ramp
   axis with the two recorded heights; a cell of a segment's own corridor
   that its slab holds gets the axis height ([Ramp](#ramp), step 7), the
   last such segment in order winning; a cell no slab holds, beyond an
   inner point (a turn's outer corner), gets that point's height; cells
   before the first point and past the last are left out;
11. writes the heights: with `"grade"` each graded cell becomes its grade;
    with `{"carve": depth}` the recorded heights are the bed, and each
    graded cell becomes the bed where it is above it and stays where it is
    at or below it, so a carve never raises a cell (the depth is only a
    client's hint for where to put a new bed below the ground); cells
    of chunks that do not exist, and the bank, are left out; with
    `check_walkable`, refuses graded cells that are not 4-connected, then
    (after a height stacking past 32 bits, target.unsupported) a side edge
    between two graded cells that rises more than `movement.max_step`
    (target.unsupported, naming the steepest edge); edges to anything else
    are side walls and are not checked, and nothing is changed to pass;
12. refuses with change.none when no ground cell, no height and no wall
    piece would change.

| What | Rule (frozen for `draw_road`) |
|---|---|
| Centre | the ramp corridor of the points and the radius, clipped to the view |
| Bank | the corridor of radius + width minus the centre |
| Cap | 4,096 cells of centre and bank together, never truncated |
| Paint | the style's value, or its palette's draw from the seed; one seed for both bands |
| Grade | per segment, ADR 0015's axis height in its slab; the later segment wins; a corner's wedge takes the corner's height; end caps left out |
| Carve | the heights are the bed: `min(height, bed)`, never raised |
| Check | with `check_walkable`: graded cells 4-connected, every side edge between two of them at most `max_step`; side walls exempt; nothing changed to pass |
| Wall line | the 4-connected line between consecutive points: along x when `(2i + 1)·dy ≤ (2j + 1)·dx`, else along y |
| Mask | north 1, east 2, south 4, west 8 over neighbouring wall tiles; at the two ends also over existing pieces of the style |
| Skip | a wall tile holding one of the style's pieces gets none |
| Re-orient | a piece of the style in the active view at or beside an end whose mask the wall changes: `set` of its `proto` (and render `layer` if the grant differs), uid, fields and inventory kept; no other existing piece changes |
| Pieces | the table's prototype per mask, increasing `[x, y]`, each a placement's insert with a new uid |
| Wall cap | 1,024 pieces placed and re-oriented, never truncated |

The result is one transaction: the ground `terrain.set` on the style's
grid, then the `terrain.set` on `height`, each cell in increasing `[x, y]`
order and expecting its committed value, either left out when it changes
nothing, then one `object.insert` per wall piece, on top of its tile's
stack with the grant's render layer and defaults and a uid drawn from the
session's uid source after the revision check, as a stamp's are, then
the `set`s of the re-oriented pieces, addressed by tile and stack index.
Undo is
World's exact inverse, one step. No refusal code is new. The step origin
keeps the pieces' uids in insertion order (`StepOrigin::placed_objects`),
and the change's notes start with the occupied-tile warning for pieces
landing on tiles that already hold another object, then a note counting
re-oriented pieces (by tile; they are not among the placed uids) and one
counting skipped tiles. Replayed, a road with walls prepares the same bytes but
for the uids and the `result` digests of the files they are written into.
`Session::draw_road_changes` answers what a road would change, its wall
pieces included (tile, mask and prototype, no uid) and the pieces it
re-orients, from the same code,
refused as its dispatch would be; the desktop previews a road being drawn
from the points clicked so far, with no line to the pointer. Roads drawn
without a style
stay gestures of existing edits, graded by "Grade road".

## Stamps

`PlaceObjects { plane, layer, x, y, objects, expected }` places a stamp:
several new objects in one change
([ADR 0009](../decisions/0009-place-objects.md)). `x, y` is the anchor
tile; each of `objects` is a `StampObject { proto, offset, look }`, a
prototype, its offset `[dx, dy]` from the anchor, after any rotation or
mirroring the caller applied (the engine has no transform), and its look
as for a `Place`. The objects are copied into the action, never named: a catalog stamp and a copy
captured from the map are two sources of the same list. When it is
prepared, the engine (`tilewright_editor_ui::stamp` and the session), in
this order:

1. checks the objects: 1 to 64 (`MAXIMUM_STAMP_OBJECTS`; none is
   input.invalid, more input.budget), each offset at most 4,095 either way
   on both axes (`MAXIMUM_STAMP_OFFSET`, input.budget). Objects may repeat
   and may share a tile;
2. refuses, with grant.missing, a stamp any of whose prototypes the
   catalog's `editing.objects` does not grant (checked before the view, as
   for a `Place`), and, with input.invalid, one that names a look its
   prototype does not have, naming the object by its position;
3. refuses, with scope.outside_view, a stamp any of whose objects lands
   outside the active view (its plane, spatial layer and bounds), or whose
   tile would overflow. The whole stamp is refused, never clipped; the
   anchor itself need not be a tile of the view;
4. refuses a stale revision with revision.stale;
5. draws one new uid per object, in object order, each unused in the World
   and among the stamp's own (uid.unavailable when the source cannot give
   one);
6. prepares one transaction of one `object.insert` per object, in object
   order, each exactly the operation `Place` writes for one object with that
   look on that tile, without the facing a `Place` may add: on top of the
   tile's stack, with its uid, the grant's render layer and its defaults.
   World validates every object; a refusal is world.refused and leaves
   nothing behind.

No refusal code is new. Undo is World's exact inverse of the whole
transaction: one remove per object, every byte restored, a chunk the
stamp created removed again. The change's notes give, before the note of
each insertion, one warning when objects land on occupied tiles: "Warning: 2 of
the 3 new objects land on tiles that already hold an object or another
new one; each is added on top." A tile is occupied when the committed World
holds a top-level object there, on the same plane and spatial layer, or
an earlier object of the same stamp lands on it. The World format stacks
objects, so this never refuses anything. The warning is given when the
stamp is placed, not on its Undo or Redo: a Redo lands on the same World
the original placement was judged against, and gives the insertion notes
only. A published stamp leaves the
selection as it was (a selection holds one object); its uids are its
step's `StepOrigin::placed_objects`.

The desktop's catalog stamps (`editing.stamps`) are one source of the
list: Place mode turns and mirrors a stamp's offsets with R and M
(`tilewright_editor_ui::stamps`, [the prototype guide](OFFLINE-PROTOTYPE.md#stamps))
and records the final offsets, so the engine still has no transform.

## Scatter objects

`ScatterObjects { plane, layer, cells, scatter, seed, expected }` places
objects on some of the covered tiles in one change
([ADR 0026](../decisions/0026-scatter-objects.md)). `cells` are a brush
stroke's. `scatter` is an `ObjectScatter`: `entries` (each a prototype, an
optional look and a weight), `density` (drawn tiles of a thousand),
`distance` and an optional `ground` (a ground grid and the values objects
may stand on). When it is prepared, the engine
(`tilewright_editor_ui::scatter_objects` and the session):

1. checks that the cells are a stroke's (1 to 4,096, distinct and ordered),
   then the settings: 1 to 32 entries (more is input.budget), weights 1
   to 10,000, density 1 to 1,000, distance 1 to 16, and 1 to 256 ground
   values (more is input.budget), distinct and increasing (input.invalid);
2. refuses a prototype the catalog does not grant (grant.missing), a look
   it does not have (input.invalid), a ground grid that is none
   (target.unknown) and a cell outside the active view
   (scope.outside_view), in this order;
3. draws each cell. With terrain scatter's `mix` and `G` and its draw `h`
   of the seed, layer and tile, the tile is drawn when
   `((h >> 32) * 1000) >> 32 < density`, and `k = mix(h + G)` picks its
   entry by weight, in the listed order;
4. leaves a drawn tile free when its object, over its catalog footprint,
   would cover a tile that another top-level object covers, one without
   ground, or one whose value is not among `ground`'s;
5. leaves it free when an object of one of the entries' prototypes stands
   nearer than `distance`, also outside the view. The distance of two
   objects is that of the nearest two tiles they cover, compared as
   `dx² + dy² < distance²`;
6. of the tiles left, gives a tile its object when no other nearer than
   `distance` has a lower `(mix(k + G), x, y)`;
7. refuses more than 1,024 objects (`MAXIMUM_SCATTERED_OBJECTS`) whole with
   input.budget, and none with change.none, saying how many drawn tiles
   were blocked or too near;
8. refuses a stale revision with revision.stale, draws the uids as for a
   stamp, and prepares one `object.insert` per object, by increasing x,
   then y, each what `Place` writes with that look.

The rule is frozen for `scatter_objects`: the same action in the same World
with the same catalog footprints and grants places the same objects.
`Session::scatter_objects_plan(plane, layer, cells, scatter, seed,
expected)` returns them from the same code without preparing anything. The
change's first note counts them ("Scatters 12 objects over 64 tiles: ...")
and the drawn tiles that stayed free. The desktop's
[scatter brush](OFFLINE-PROTOTYPE.md#scattering-objects) and the catalog's
`editing.scatters` are sources of the settings; the action never names
them.

## Remove objects

`RemoveObjects { plane, layer, cells, protos, skip_layers, expected }`
removes every granted object on the covered tiles in one change
([ADR 0018](../decisions/0018-remove-objects.md)). `cells` are a brush
stroke's; `protos` is `None` for every granted prototype or a filter of
prototypes; `skip_layers` is `None` or the render layers whose objects
stay (the desktop names the layers it hides, ADR 0021, E3). When it is
prepared, the engine
(`tilewright_editor_ui::remove_objects` and the session), in this order:

1. checks the cells by the stroke rule: 1 to 4,096 (input.budget), distinct
   and increasing (input.invalid);
2. refuses, with scope.outside_view, a cell outside the active view (its
   plane, spatial layer and bounds);
3. refuses, with grant.missing, a catalog whose `editing.objects` grants no
   prototype; checks the filter, 1 to 64 prototypes (`MAXIMUM_FILTER_PROTOS`,
   input.budget) distinct and increasing (input.invalid); and refuses, with
   grant.missing, a filter prototype the catalog does not grant, naming its
   position; checks `skip_layers`, 1 to 64 render layers
   (`MAXIMUM_SKIP_LAYERS`, input.budget) distinct and increasing
   (input.invalid), and refuses, with target.unknown, one that is not a
   render layer of the profile, naming its position;
4. collects, cell by cell in order and on each tile from the top of its
   stack down (descending stack index among the tile's top-level objects),
   every object whose prototype is granted and in the filter; objects the
   catalog does not grant stay and are counted. So do granted objects the
   filter holds on a skipped layer, and a note says "1 object on a skipped
   layer stays: skip_layers names its layer." Cells of chunks
   that do not exist hold nothing;
5. refuses more than 1,024 objects (`MAXIMUM_REMOVED_OBJECTS`) whole with
   input.budget, naming the count, never cutting the list short; then
   refuses an empty list with change.none, saying how many ungranted
   objects, and objects of skipped layers, stay;
6. refuses a stale revision with revision.stale;
7. prepares one transaction of one `object.remove` per object, in that
   order, each addressed by `plane`, `layer`, `at` and `index` and
   expecting `{proto}`, or `{proto, uid}` for an object with a uid. World
   carries the operations out in order, and removing the top of a stack
   first keeps each lower object's index, so every index is the object's
   index in the committed World. Objects without a uid are removed alike.

No refusal code is new. The rule is frozen for `remove_objects`, with
`skip_layers` part of it: everything the plan depends on is in the action
or the committed World, so a step dispatched again removes the same
objects; an action without `skip_layers` is exactly the rule before it
(amended for ADR 0021, E3). Undo is
World's exact inverse: every object, inventory included, back at its
index, byte for byte, in one step. The cap is measured against World's
4 GiB work limit with chunk files at the editor's 1 MiB per-document load
bound: a full 1,024 removals from one such chunk take 46.9 % of it (ADR
0018, "The cap").

`Session::remove_objects_changes(plane, layer, cells, (protos,
skip_layers), expected)` returns what the dispatch would remove (the
removals in order, each its tile, index, prototype and uid, and the counts
of ungranted objects and objects of skipped layers that stay) from the same code, reading only the committed World; its refusals
are the dispatch's.

The change's notes start with a summary: "Removes 5 objects from 3 tiles:
2 bush, 2 marker, 1 stone. 3 inventory objects are deleted with them.
Freed uids held_a, held_b, low_marker, 2 more; do not reuse them for other
objects. Warning: anchor arrival, portal gate_east target a cleared tile;
they will still target those tiles after the removal." Then, when objects
stay, "1 object on the covered tiles is not granted by the catalog and
stays." Then the per-object warnings every removal has, for at most 8
objects; a removal by tile and index is described like one by uid, and an
object without a uid is named by its prototype and tile ("the bush at
(5, 5)"). Like a stamp's warning, the summary is given when the removal is
dispatched, not on its Undo or Redo.

## Draw order

Objects on one tile are drawn by render layer, then by sub-layer, then in
the order their chunk lists them, the later in front. Two actions change
the last two ([ADR 0024](../decisions/0024-stack-picking.md)); both address
the object by uid.

`Reorder { uid, to, expected }` moves the object among the objects of its
own render layer and sub-layer on its tile: `Up` in front of the next one,
`Down` behind the previous one, `Top` in front of all of them, `Bottom`
behind all of them. It is one transaction that tests the uid and the
prototype, removes the object from its chunk's list and inserts it, as the
source spells it, at its new place. The lines above an object, and what
follows it on its own line, belong to it: its comments go with it, and those
of every other object stay with theirs. What stands between an object and its
comma belongs to that object, also on later lines. What follows the list's opening
bracket on that line, and what stands below the last object's line, stays.
World's `object.move` would drop some of these comments. Objects of other
groups that stand between them in the list keep their own order. An object
already there is refused with change.none, whose message says what lies
beyond: another render layer, another sub-layer or no object. More than
about half a mebibyte of comments around the object can be too much for one
transaction, and is then refused with input.budget.

`SetSubLayer { uid, sub_layer, expected }` sets the sub-layer, a signed
16-bit integer. It is one `set` expecting the stored value as the source
spells it, after a test that there is none when the object has no
`sub_layer` (which is sub-layer 0). The object's place in the list stays.
The sub-layer it has is refused with change.none.

Both check, in this order: target.unknown for an unknown uid; the
prototype in `editing.objects`, or grant.missing; an object placed (else
target.unsupported) in the active view (else scope.outside_view), as for
`Remove`; revision.stale; then change.none. No refusal code is new. Undo is
World's exact inverse.

Objects without a stored `layer` count as a group of their own, because the
editor does not know their prototype's layer.

The renderer first compares how far to the front an object's footprint
reaches and, in an isometric view, whether it lies flat or stands: between
objects that differ in that, the edit is saved but the picture and the
`stack` answer may not change
([ADR 0024](../decisions/0024-stack-picking.md#known-limit)).

`tilewright_editor_ui::stack_order` answers from a World alone: `place`
(the object's group, its place in it and what lies beyond) and
`destination` (the index a move goes to). The desktop's rows and the engine
use the same functions.

## Refusal codes

Every `SessionError` carries a stable `RefusalCode` (`code()`, and
`as_str()` for its text) beside its message (`message()`, also `Display`).
Messages are for people and may be reworded; codes are stable.

| Code | Meaning |
|---|---|
| `session.blocked` | The session is blocked after an uncertain publication; only Reopen is accepted. |
| `revision.stale` | The action names a source revision other than the open one. |
| `source.changed` | The source on disk differs from the World the session opened. |
| `source.invalid` | The source cannot be read, is not UTF-8, does not parse or load, or lacks a document the action needs. |
| `catalog.refused` | The editor catalog or its resources no longer verify. |
| `selection.stale` | A selection names a stale frame or an unknown semantic key. |
| `grant.missing` | The catalog does not grant this edit, for example an erase on a grid without `erase: true`. |
| `scope.outside_view` | The target is outside the active view, or for zone management and anchor deletion outside the view's plane. |
| `target.unknown` | The named object, plane, zone, anchor, grid or field does not exist. |
| `target.exists` | A new id is already used. |
| `target.in_use` | The target is still referenced and cannot be deleted. |
| `target.unsupported` | The target exists but cannot take this edit, for example an object in an inventory, or a tile whose height is outside the catalog's height range. |
| `hierarchy.cycle` | A zone parent would make a cycle. |
| `input.identifier` | A new id does not have the World identifier shape. |
| `input.invalid` | The action's input is malformed, for example unordered stroke cells. |
| `input.budget` | The action's input exceeds a value, length or count budget. |
| `change.none` | The action would change nothing. |
| `actor.invalid` | The actor is empty, too long, has a character outside printable ASCII, or starts or ends with a space. |
| `world.refused` | World refused the prepared transaction; nothing was published. |
| `history.full` | History has no room for another step. |
| `history.nothing_to_undo` | There is no step to undo. |
| `history.nothing_to_redo` | There is no step to redo. |
| `recovery.failed` | The recovery store did not retain the inverse; nothing was published. |
| `publish.failed` | Publication failed; the status reports what was applied. |
| `publish.unverified` | Publication was applied, but the reopened source differs or does not reopen. |
| `reopen.blocked` | Reopen found differing source or an uncertain publication. |
| `uid.unavailable` | No unused uid could be drawn for a new object. |
| `action.invalid` | An action is not in the [Action JSON form](SANDBOX.md#the-action-json-form) the sandbox runner and the MCP editing server take. |
| `action.budget` | An action in the Action JSON form exceeds a string, stroke or value bound. |
| `internal.unexpected` | An unexpected internal failure: a bug, not a property of the input. |

A test checks that every code is listed here exactly once.
The codes pending.exists, pending.none and review.incomplete, which nothing
produced after [ADR 0013](../decisions/0013-no-review-step.md) removed the
pending change and the review gate, are gone. The two `action.*` codes are
the sandbox crate's refusals of an action's JSON form; they were called
proposal.invalid and proposal.budget until the same ADR's third step
renamed them. The
sandbox runner returns these codes as they are and adds its own `request.*`
codes for lines it cannot read as a request ([docs/SANDBOX.md](SANDBOX.md)).
