# ADR 0018: removing the objects in an area, `remove_objects`

Status: accepted, 2026-12-06 (issue #58, terrain tools pull request 8 of 12).

Clearing an area of objects, such as the trees where a road will go, takes
one `remove` per object today: many steps, many undos, and objects without
a uid cannot be removed at all, because `remove` addresses its object by
uid. World already removes objects by tile and stack index as well as by
uid (World TRANSACTIONS.md, section 2), and one transaction may hold any
number of `object.remove` operations with one exact inverse. This pull
request adds the engine half of the area eraser: a new kind, its wire form
and its MCP schema entry. The desktop's area eraser in Place mode is pull
request 9.

## Owner decisions, 2026-12-05

From the terrain tools design (`design-b-erase.md`, option C), approved
with its defaults:

1. **One recorded edit removes every granted object on the covered
   tiles**, together with its inventory, with an optional prototype filter;
   objects the catalog does not grant stay, and a note counts them.
2. **Objects without a uid are removed too**, addressed by tile and index.
   Grants are per prototype, and an area left with ungranted-looking
   leftovers looks broken.
3. **The grant is the existing per-prototype `editing.objects` grant**,
   which already grants deletion. No catalog change is needed.
4. **A cap, measured, refused whole**: above it the action is refused with
   input.budget and the count, never truncated.

## The action

`RemoveObjects { plane, layer, cells, protos, expected }`, `remove_objects`
in the Action JSON form and the MCP `edit` tool (the 24th kind).
`cells` follows the stroke rule: 1 to 4,096 distinct cells in increasing
order, each a tile of the active view. `protos` is `null` (every granted
prototype) or 1 to 64 distinct prototypes in increasing byte order, each
granted. `skip_layers` (added 2026-12-13, ADR 0021 E3) is left out for
none, or 1 to 64 render layers of the profile in increasing byte order,
whose objects stay; the desktop names the layers it hides there. Like
every stroke kind the cells are recorded, so the desktop's brush stays the
desktop's.

## The rule (frozen for `remove_objects`)

These are part of what a recorded area removal means; a different rule
needs a new kind.

- **What is removed.** On each covered tile, every top-level object of the
  view's plane and spatial layer whose prototype `editing.objects` grants
  and, with a filter, whose prototype the filter names. An object goes with
  its whole inventory, as `remove` takes it. An inventory entry is never
  addressed by itself.
- **The order.** Cells in their recorded order; on each tile, from the top
  of its stack down: descending stack index, the index among the tile's
  objects in list order (World's stacking order). World carries a
  transaction's operations out one after another (TRANSACTIONS.md, section
  6), and an object's index counts only the objects below it on its tile,
  so removing the top first leaves every earlier index valid. Each
  operation's index is therefore the object's index in the committed World.
- **Addressing.** Each removal is one `object.remove` addressed by
  `plane`, `layer`, `at` and `index`, with `expect` naming the object's
  `proto`, and its `uid` when it has one. That reaches objects without a
  uid, and any object that is not what the step saw is a conflict, not a
  removal of another object. Because `expected` pins the revision, the
  editor never rebases the step.
- **One transaction.** All removals are one transaction: one undo step,
  and Undo is World's exact inverse, which reinserts every object,
  inventory included, at its index, byte for byte. Removing objects never
  deletes a chunk that still holds ground, heights or zones; World deletes
  a chunk only when the change leaves it wholly empty, and Undo recreates
  it with its exact text.
- **Determinism.** The plan is a pure function of the cells, the filter,
  the skipped layers, the catalog's grants and active view, and the
  committed World. No uid is drawn and nothing is random. The optional
  `skip_layers` (ADR 0021, E3) is part of the action, never view state:
  the desktop names there the render layers it hides, so a recorded
  removal removes the same objects wherever it is dispatched again
  (amended 2026-12-13).

## Refusals, in order

1. The stroke rule: no cells or more than 4,096 is input.budget, cells not
   distinct and increasing input.invalid.
2. The view: a cell outside the active view (its plane, spatial layer and
   bounds) is scope.outside_view.
3. The grants: a catalog that grants no object prototype is grant.missing;
   then the filter's shape (none or more than 64 is input.budget, an order
   that is not strictly increasing input.invalid); then a filter prototype
   the catalog does not grant is grant.missing, naming its position; then
   the skipped layers' shape (none or more than 64 is input.budget, an
   order that is not strictly increasing input.invalid), and a skipped
   layer that is not a render layer of the profile is target.unknown,
   naming its position.
4. The cap: more than 1,024 objects to remove is input.budget, naming the
   count ("the covered tiles hold 1029 objects to remove, more than the
   1024 one action removes; remove them in smaller areas"). Nothing is cut
   short.
5. Nothing to remove is change.none, saying how many ungranted objects,
   and objects of skipped layers, stay there when there are any.

Then, as for every edit, a stale `expected` is revision.stale, and World's
refusal of the prepared transaction world.refused.

## The cap

**1,024 objects per action.** World charges each operation its own size,
the size of every document it reads, once per operation, and the size of
each edit it makes, which parses the file again (TRANSACTIONS.md, section
11), against a work limit of 4 GiB. A removal by tile reads only the chunk
that holds its object, so it costs about twice that chunk file, and the
worst case is every removal in one chunk file at the largest size a
session loads. History also runs World's undo check, whose rounds are each
held to the same budget.

Measured on 2026-12-06 with
`cargo test -p tilewright-editor-ui --test remove_objects measure_the_cap -- --ignored --nocapture`
(World 0.2.6, the workspace's dev profile, which optimises dependencies),
by bisecting the least work budget under which World plans the sealed
transaction and passes its undo check:

| Chunk file | Load options | Removals | Least work | Of 4 GiB | Dry run |
| ---: | --- | ---: | ---: | ---: | ---: |
| 1,048,282 bytes | the editor's (`prototype_load_options`, 1 MiB per document) | 1,024 | 2,012,217,344 bytes | 46.9 % | 3.5 s |
| 67,106,068 bytes | World's defaults (64 MiB per document) | 4 | 512 MiB | 12.5 % | 2.1 s |
| 67,106,068 bytes | World's defaults | 8 | 1 GiB | 25 % | 3.0 s |
| 67,106,068 bytes | World's defaults | 16 | 2 GiB | 50 % | 4.7 s |

The first row is the cap's worst case in every editor session: the
desktop and the sandbox runner (and so the MCP editing server) open worlds
with `prototype_load_options`, under which World refuses to load any
document over 1 MiB. A full 1,024 removals from a chunk just under that
bound take 46.9 % of the limit, a margin of more than two, in 3.5 s. A
test (`the_measured_worst_case_fits_with_margin_and_one_more_is_refused`)
builds that chunk, checks that the action fits within half of the limit,
undo check included, and that a 1,025th object refuses the whole action.

The other rows are for an engine opened with World's own load options,
which no editor front end does: each removal from a chunk file near
World's 64 MiB document limit costs about 128 MiB, so about 31 removals
from one such chunk fit. Past that World refuses the prepared transaction
(tx.limit, world.refused here) before anything is written: the action is
still refused whole, never cut short. A cap low enough to stay clear there
(16, for the same margin) would cut every action in every world the editor
can open by a factor of 64 to guard a load the editor never uses, so the
cap is measured against the editor's own bound. Should a front end ever
load larger documents, the cap must be measured again.

**Three caps on object operations.** `place_objects` keeps its 64
(ADR 0009, a coordinator choice), `remove_objects` has 1,024, and the
walls of `draw_road` (pull request 12) will measure their own. They bound
different things: a stamp is a hand-made group, an area removal a brush
stroke over a map.

## Warnings

- **The summary comes first**, before every other note, as a stamp's
  occupied-tile warning does: "Removes 5 objects from 3 tiles: 2 bush,
  2 marker, 1 stone. 3 inventory objects are deleted with them. Freed uids
  held_a, held_b, low_marker, 2 more; do not reuse them for other objects.
  Warning: anchor arrival, portal gate_east target a cleared tile; they
  will still target those tiles after the removal." Prototypes are counted
  in name order (at most 8 by name, the rest together); uids in removal
  order, an object's before its inventory's (the first 3, then a count); a
  cleared tile is one an object is removed from, and the portals counted
  are those anywhere in the World that lead to one, other than the objects
  removed.
- **Then the ungranted count**, when there is one: "1 object on the
  covered tiles is not granted by the catalog and stays."
- **Then the per-object warnings** every removal already has (`removal.rs`):
  inventory carried, portals and anchors that target the object's tile,
  and the uids freed, for at most 8 objects, then "Further deletions are
  not described here." They now describe removals addressed by tile and
  index as well as by uid: the object is found in the committed World at
  its index after the earlier removals on the same tile, as World carries
  them out, and an object without a uid is named by its prototype and tile
  ("the bush at (5, 5)"). A tile+index removal after an insertion or a
  move in the same transaction is not described, since its index no longer
  names a committed object; no editor kind writes such a transaction.

## Implementation decisions (this pull request, not the owner's)

- **A catalog that grants no object prototype refuses with grant.missing**
  rather than change.none, so that, as for every other kind, an ungranted
  catalog refuses the kind itself.
- **The filter has one form**: `null`, or distinct prototypes in
  increasing byte order, as stroke cells are increasing, so one intent has
  one recorded form. Its 64 matches the stamp's object count; a filter that
  needs more is better as `null`.
- **`Session::remove_objects_changes`** returns the plan (the removals in
  order and the ungranted count) from the same code the dispatch uses, for
  the desktop's preview in pull request 9.

## Not decided here

The desktop's area eraser and its key (pull request 9), and whether
`draw_road` clears a corridor's objects with this rule (pull request 10).
