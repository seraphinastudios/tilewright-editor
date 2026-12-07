# ADR 0014: erasing ground, granted per grid

Status: accepted, 2026-12-05 (issue #58, terrain tools pull request 1 of 12).

The terrain tools can write any granted value into a ground grid but never
take one away. A user who painted ground where none belongs (a void, the
world's edge, a cut-out) can only paint another value over it, and a hand
override on a grid that terrain transitions draw into cannot be removed at
all. World already accepts the empty value: a `terrain.set` cell may hold
`null` (World TRANSACTIONS.md, section 5), and World deletes a chunk that a
change leaves wholly empty. Zones can already be emptied this way
(`paint_zones` with `zone: null`). Only the editor's grant check stopped
ground: it required a granted value.

## Owner decisions, 2026-12-05

1. **Erase goes through the existing kinds.** `paint`, `paint_stroke` and
   `fill_terrain` (fill and replace) take `proto: null` to write the empty
   value; a road, which finishes as a `paint_stroke`, erases along its path
   the same way. No new action kind.
2. **The grant is an optional per-grid flag, `erase: true`, in the
   catalog's `editing.terrain` entries**, chosen over listing `null` in
   `values` and over granting erase implicitly with any terrain grant.
3. **Erasing the transitions' terrain layer clears only that grid**, and
   the change notes how many hand-placed tiles remain at the erased tiles
   on the grids transitions draw into.

## Why a flag

- **`null` in `values`** says exactly what is granted, but it changes the
  type of an existing member. The MCP `catalog` tool's `terrain_palette`
  and overview's `catalog.grants.terrain`, and the CLI's `catalog --json`
  and `overview --json`, list those values as World identifiers; clients
  that read a list of strings would break, and both output schemas would
  change.
- **An implicit grant** with any terrain grant would let every existing
  catalog erase ground, and so delete chunk files, without anyone having
  asked for it.
- **A flag** is an optional member, which ADR 0004's versioning rule allows
  within a catalog format version, as ADR 0005 applied it to
  `editing.palettes`: every member of the format is closed, so a released
  editor that does not know `erase` refuses the catalog ("unknown or missing
  catalog key") instead of ignoring it. A catalog without the member, or
  with `erase: false`, loads exactly as before, and `values` stays a
  non-empty list of strings everywhere it is read or reported.

## What erase means

- **One grid, one op.** An erase is the same single `terrain.set` a paint
  is, each cell `"value": null` and expecting its committed value. It
  changes only its own grid. A stroke or a fill is still one transaction
  and one undo step.
- **On a derived grid it is "Clear override".** A grid that terrain
  transitions draw into holds only hand-placed tiles; erasing a cell there
  removes the hand-placed tile, so the transition's own tile shows again.
  It needs the erase grant on that grid, like any erase. The desktop will
  label it "Clear override" there (terrain tools pull request 5); the
  engine, the wire form and the MCP server need nothing different.
- **An erased terrain tile draws no edges.** World's resolver skips a tile
  with no terrain for both kinds of transitions: an outside transition draws
  only onto tiles that hold a terrain, and an inside transition treats an
  empty neighbour as showing its own terrain (World FORMAT.md, section 13).
  So an erase leaves a hard cut, with no shore or edge on either side; to
  get an edge, paint a base terrain instead. A hand-placed tile still stored
  on a derived grid at an erased tile stays drawn, because the resolver keeps
  stored cells; that is what the note counts.
- **Chunks.** World deletes a chunk a change leaves wholly empty: no terrain
  on any grid, every height 0, no zones and no objects. An erase usually
  leaves its chunk in place, because heights, zones or objects remain. When
  it deletes one, a note says how many; undo restores each exactly
  (`document.create` with its text, World TRANSACTIONS.md). A deleted chunk
  drops out of sculpting and zone painting, which skip missing chunks, until
  painting creates it again.

## Implementation decisions (this pull request, not the owner's)

These were chosen by the implementing agent; the owner can revisit any of
them.

- **`proto` stays a required member that may be `null`** in the Action
  JSON form (docs/SANDBOX.md), as `paint_zones`'s `zone` already is. A
  string reads exactly as before, so no recorded step and no client
  changes; the MCP `edit` schema gives `proto` of those three kinds an
  `anyOf` of the string and `null`. A placement's `proto` still refuses
  `null`.
- **An erase never creates a chunk.** Cells that already hold no terrain
  on the grid, and cells of chunks that do not exist, are left out of an
  erase of any kind, a single `paint` included (a paint of a value keeps
  its old behaviour). An erase that would change no cell is refused with
  `change.none`.
- **Refusals reuse the existing codes.** An erase on a grid without the
  flag is refused with `grant.missing`, checked before the view as for a
  value, with its own message; outside the view `scope.outside_view`; a
  stale revision `revision.stale`.
- **Fill and replace match as before.** The start cell's value decides the
  region, an empty start cell matching empty cells; an erase from an empty
  start cell changes nothing. The region does not depend on the target.
- **The notes.** After an erase the engine reads the active view of the
  committed and the prepared World. On the transitions' terrain layer it
  counts, per derived grid, the erased tiles that still hold a hand-placed
  tile there, advising an erase on that grid only when the catalog grants
  it (otherwise saying that clearing them needs that grant); on any grid
  it counts the chunks the change deleted. Both are
  notes, not refusals, like every other note.
- **Reports.** The catalog report (`catalog` tool, `catalog --json`) gains
  `erase`, the list of grids that grant it, and overview's terrain grant
  rows gain `erase: true`; each only when granted, so the report of every
  other catalog is byte for byte unchanged.

## Not decided here

The desktop's Empty row and its key (pull request 5), area object removal
(`remove_objects`, pull request 8), and how `by_terrain` (pull request 3)
combines with an erase.
