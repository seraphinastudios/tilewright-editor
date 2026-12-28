# The MCP editing server

`tilewright-editor sandbox-mcp` serves editing in one agent sandbox to a
[Model Context Protocol](https://modelcontextprotocol.io) client over
stdio: the sandbox runner's requests ([docs/SANDBOX.md](SANDBOX.md)) as
MCP tools, and the read-only server's observe tools ([docs/MCP.md](MCP.md))
on the sandbox world. An agent edits its own provisioned copy, and each
edit, undo and redo is published into that copy at once; what it
published stays there, and a person reviews the difference afterwards
([ADR 0013](../decisions/0013-no-review-step.md)). No tool makes, lists or
deletes a sandbox, or reaches a person's world.

It is the crate `tilewright-editor-mcp-sandbox`. The read-only server
(`tilewright-editor mcp ROOT`, crate `tilewright-editor-mcp`) is unchanged
and cannot reach any of this: it names no session or sandbox
(`tools/check-architecture.sh`), and this crate depends on it, not the
other way round.

**No MCP client product has been tested against this server**, and no
native window was involved in testing it. It is tested with its own stdio
tests (goldens, the line runner's replies, schema agreement, world-text
marking, a fuzz test), an end-to-end test through the binary and the
provisioner, and the Linux packaging smoke test.

The owner decided (2026-11-14 and 2026-11-15): MCP revision 2026-07-28
only, hand-written JSON-RPC over stdio with no SDK and no async runtime;
an agent edits only in its own provisioned sandbox; no agent
tool publishes to the project or creates a sandbox; the agent's actor comes from the operator's
flag, and the name a client gives itself is only an untrusted label. On
2026-12-03 the owner dropped the proposal (and the `submit` tool) an agent
used to hand its steps over with: the person reviews the sandbox copy's
difference instead, and each edit is published at once, with no review
step (the `review`, `accept` and `cancel` tools are gone).

## Starting it

The provisioning helper starts it, with `--mcp`:

```sh
python3 tools/provision-sandbox.py --mcp \
  --world /path/to/world \
  --destination-parent /absolute/private/sandboxes \
  --actor agent:example --client-label "example client" \
  --editor /path/to/tilewright-editor
```

The helper is the one of [docs/SANDBOX.md](SANDBOX.md#starting-a-sandbox),
with the same checks, copy (or git worktree, with `--repository`,
`--base` and `--world-path`), receipt and descriptors; `--mcp` only makes it
replace itself with `tilewright-editor sandbox-mcp` instead of
`tilewright-editor sandbox`, with the same options. It prints nothing on
standard output, so the server's protocol owns standard output from its
first byte. `--mcp` needs `--editor`.

The command is fixed, so it is what an operator names in a client's
configuration of stdio servers, for example `{"command": "python3",
"args": ["/path/to/tools/provision-sandbox.py", "--mcp", "--world",
"/path/to/world", "--destination-parent", "/absolute/private/sandboxes",
"--actor", "agent:example", "--editor", "/path/to/tilewright-editor"]}`.
Every start makes a new sandbox under the parent (with the git options,
a new worktree on a new branch each time); one server process
serves one sandbox. The actor is the operator's choice, never the
client's. Remove old sandboxes by hand; nothing deletes them.

`tilewright-editor sandbox-mcp` takes exactly the runner's options
(`--world-fd`, `--recovery-fd`, `--actor`, `--receipt-sha256`,
`--client-label`) and refuses to start as the runner
does. Standard error gets the helper's line, then
`tilewright-editor sandbox-mcp: ready actor=<actor> revision=<hex>`, and
one line for each message refused as too long. The JSON-lines runner is
unchanged and still started without `--mcp`.

## A session and its end

The server's session is the sandbox's only run. There is no `quit` tool:
the client ends the session by closing the server's standard input (or its
output), and the server exits with status 0. Once a step was published,
the sandbox's recovery store holds records and the sandbox cannot be
started again, by this server or the runner. What was published stays in the sandbox's world copy, which stays on
disk for the person to review; in a worktree sandbox, `git status` and
`git diff` in its checkout show it ([docs/SANDBOX.md](SANDBOX.md#a-sandbox-that-is-a-git-worktree)).

## Protocol

The protocol is the read-only server's, unchanged, from the same code
([docs/MCP.md](MCP.md#protocol)): revision 2026-07-28 only, no
`initialize` (refused with `method.legacy`), `params._meta` with the
protocol version and client capabilities on every request,
`server/discover`, `tools/list` and `tools/call`, the same JSON-RPC errors
with the same `data.code`s, `resultType`, `ttlMs` and `cacheScope` on
discovery and the tool list, the same 64 KiB message bound. Notifications
get no reply, and, as in the read-only server and the World toolkit's, an
invalid JSON-RPC object without an `id` is treated as one and gets no
reply either (a documented divergence from JSON-RPC 2.0's own example).

Three things differ. `serverInfo`'s title is `Tilewright editor (sandbox
editing)`. Its log lines start `tilewright-editor sandbox-mcp:`. And a
message is read under wider JSON limits, so every action in the Action
JSON form fits as `params.arguments.action`: 4,096 array items, 256
object members, 22,288 values, strings up to the message bound, nesting to
32 (the read-only server's: 1,000, 128, 10,000, 16 KiB, 32). The 64 KiB
line bound is the same, so the largest strokes fit only with small
coordinates.

## Tools

`tools/list` gives the four editing tools, then the six observe tools,
on one page, in this order. Every tool has an input and an output schema
(JSON Schema 2020-12). No tool takes a path, a descriptor, an actor, a
label or a receipt.

| Tool | Arguments | Runner request | Result besides `ok`, `request`, `state` |
| --- | --- | --- | --- |
| `status` | none | `status` | `actor`, `client`, `editor`, `receipt`, `catalog`, `catalog_verified`, `view`, `recovery_failed` |
| `edit` | `action` (required) | `edit` | `applied`, `warnings`, `warnings_omitted` |
| `undo` | none | `undo` | `applied` (`null`), `warnings`, `warnings_omitted` |
| `redo` | none | `redo` | `applied`, `warnings`, `warnings_omitted` |
| `overview`, `tile`, `catalog`, `lint`, `render`, `stack` | as in [docs/MCP.md](MCP.md#tools) | none | the read-only server's reports, on the sandbox world |

The members are the runner's, described in
[docs/SANDBOX.md](SANDBOX.md#the-line-protocol). An editing tool's
`structuredContent` is exactly the reply the line runner writes for the
same request, and its first text content is that JSON serialized as sent;
a test runs one script through both on twin sandboxes and compares them
byte for byte. A refusal is the same: a result with `isError: true` whose
structured content is the runner's refusal, with `ok: false`, its stable
`code`, the engine's code in `engine` when the engine decided it, `step`
(always `null`, kept from when it named a proposal step), the runner's
`message` (which may quote world
text, as data) and the session's `state`. Each editing tool's output schema
is an `anyOf` of its success and its refusal, which exclude each other
through their `ok` consts.

An argument a tool does not take (any argument but `action`, and `action`
missing from `edit`) is refused the runner's way, with `request.invalid`,
`engine` `null`. An `action` not in the Action JSON form is refused
with `action.invalid` (or `action.budget` for a string, stroke or value
over its bound), as the runner refuses it, within both readers' limits.
Past them, both front ends refuse, but with different codes, because the
runner reads a request line under narrower JSON limits (12 levels deep,
12,800 values) than this server reads a message (32 levels, 22,288
values): a field `value` nested 9 or 10 levels deep is refused by both
with `action.budget`, one nested 11 to 28 levels deep here with
`action.budget` and by the runner with `request.parse`, and one nested
29 or more levels deep here by the parser (-32700). A test pins
these depths. The byte-for-byte comparison with the runner holds for
requests within both readers' limits.

The observe tools are the read-only server's: the same reports, paging,
cursors, `revision` argument, `render` image, caps, `hidden_layers`
argument (render layers left out of the image, view state only, never
written to the sandbox world), `rotation` and `clock` arguments (the view
turned, and the view clock that chooses each catalog animation's frame;
[docs/MCP.md](MCP.md#tools)), and errors, which
are the read-only server's one line `<tool> failed: <code>: <message>`
without structured content ([docs/MCP.md](MCP.md#errors)). `refresh` is
not offered: the snapshot follows the sandbox on its own (below). A sandbox
world whose catalog contains project art is served the same way, with the
same `catalog.project_art` member and marked `render` images
([docs/MCP.md](MCP.md#project-art)); the sandbox copy, like the world it was
made from, holds that art, and `render` sends its pixels to the client.

### The `action` argument

`action` is one Action in the Action JSON form
([docs/SANDBOX.md](SANDBOX.md#the-action-json-form)), the one wire form
for edits:
`kind` and exactly that kind's members, every one present, `null` for an
absent option, and `expected`, the sandbox revision it was made for
(`state.revision`); a height edit may also hold `walkable`, a ramp
`check_walkable`, a `paint_stroke` or `fill_terrain` `by_terrain`, and a
`draw_road` both `check_walkable` and `by_terrain` (a cliff holds neither
`walkable` nor `check_walkable`).
The input
schema says this as an `anyOf` with one choice per kind (27), each listing
exactly its members as required (a height edit's `walkable`, a ramp's or
road's `check_walkable` and a stroke's, fill's or road's `by_terrain` are properties
but not required; the `proto` of `paint`, `paint_stroke` and
`fill_terrain` is required and may be `null`), with `additionalProperties: false`, and at the action's root the list of kinds
and the two members every kind has. It uses only keywords that draft-07
and 2020-12 read alike: `anyOf` rather than `oneOf` (the kinds' consts
already exclude each other, and more hosts take `anyOf`), and a cell or a
location's `at` as `items` with `minItems` and `maxItems` 2 rather than
`prefixItems`, which a draft-07 reading would turn into "no item allowed". Strings are at most 4,096 characters
and hold no NUL; `x`, `y` and a cell's coordinates are integers of
magnitude at most 2^53 − 1; `layer` is a 32-bit integer; `cells` holds 1 to
4,096 distinct `[x, y]` pairs; `contiguous` (of `fill_terrain`) is a
boolean; `proto` (of `paint`, `paint_stroke` and `fill_terrain`) is a
terrain value the catalog grants on `grid`, or `null` to erase: the cells
then hold no terrain on that grid ([ENGINE.md, Erase](ENGINE.md#erase),
[ADR 0014](../decisions/0014-erase.md)). Erasing needs the grid's erase
grant, which the `catalog` tool lists under `erase` (a member present only
when some grid grants it); without it the edit is refused with
`grant.missing`. Cells already without terrain, and cells of map chunks
that do not exist, are left out, so an erase never creates a chunk; a
chunk an erase leaves wholly empty is deleted, the edit's `warnings` say
so, and `undo` restores it. On the terrain layer the warnings also count
the erased tiles that still hold a hand-placed tile on a grid transitions
draw into. `by_terrain` (of `paint_stroke` and `fill_terrain`, optional,
`false` by default) matches the terrain of the World profile's
transitions rather than the raw value ([ENGINE.md, By
terrain](ENGINE.md#by-terrain), [ADR
0016](../decisions/0016-by-terrain.md)); the `catalog` tool's
`terrain_palette` names each value's terrain and marks variants. A stroke
whose `proto` is a terrain's first prototype leaves out cells already of
that terrain, so their variants survive; with a variant, a value in no
terrain or `null` it changes nothing. A fill or replace from a cell of a
terrain covers every cell of that terrain, variants included; from an
empty cell or a value in no terrain it matches the raw value. As for the
stroke, a first prototype then leaves out the region's cells already of
its terrain, so filling a terrain's region with its own first prototype
is refused with change.none, while `null` erases the whole terrain
region. It is refused with
input.invalid when the profile has no transitions or `grid` is not their
terrain layer. A `place`'s `proto` is never `null`, and its optional `facing` is a value the prototype's catalog `facing` member offers (the `catalog` tool lists each member under the prototype's `facing`), written to the member's field in the same insert in place of any default; a prototype without a member, or a value it does not offer, is input.invalid ([ADR 0022](../decisions/0022-facings.md)); a `place` and a `set_look` take one of `mix` and `variant`, both optional: a mix or a variant of the World's prototype (the `catalog` tool lists them under its `world_variants`, and the `tile` tool gives a placed object's `look`), or neither for the mix `default`. Both at once is refused by the decoder, which the schema does not say, and a name the prototype does not have is input.invalid ([ADR 0025](../decisions/0025-looks.md)); `seed` (of `scatter_terrain`) is an integer from 0 to
4,294,967,295 and `palette` names one of the catalog's palettes (the
neutral sample's is `speckle`), which the
`catalog` tool lists under `palettes`, a paged list like the others (page it
with `section: "palettes"`); `amount` (of `adjust_heights`) is an integer
from -1,024 to -1 or from 1 to 1,024 (two `anyOf` choices, so the schema
itself excludes 0) and needs the catalog's height range, which the
`catalog` tool reports as `heights`; `target` (of `flatten_heights`) is an
integer from -1,024 to 1,024 that the range must hold; `kernel` (of
`smooth_heights`) is the integer 1, written as `minimum` and `maximum` 1
so that `1.0` is admitted alike everywhere, and its description gives the
rule; `walkable` (of `adjust_heights`, `flatten_heights` and
`smooth_heights`, optional, `false` by default) is a boolean that keeps the
edit walkable under the World profile's `movement` limits, which the
`overview` tool reports: after the kind's own rule each changed cell is
clamped so that every side step it makes within the catalog's active view
is at most `max_step`, and a cell that cannot be is held at its height
([ENGINE.md, Keep walkable](ENGINE.md#keep-walkable)); it is refused with
target.unsupported when the profile has no `movement`, and the edit's
`warnings` say how the clamp changed the result; `from` and `to` (of
`ramp_heights`) are tiles `[x, y]` of the active view, `radius` is an
integer from 0 to 8, and `from_height` and `to_height` are integers from
-1,024 to 1,024 that the range must hold: the ramp sets the corridor of
`radius` around the tile line from `from` to `to`, between its ends, to an
even slope between the two heights, rounded to the nearest whole number
with an exact half upward ([ENGINE.md, Ramp](ENGINE.md#ramp),
[ADR 0015](../decisions/0015-ramp.md)); its `check_walkable` (optional,
`false` by default) refuses a ramp with a side edge between two of its
tiles steeper than `max_step`, naming the steepest edge and how far apart
the ends would have to be, and a ramp whose tiles are not all joined
through side neighbours (radius 0 on a line not along x or y, which steps
diagonally at least once, so a side step cannot cross every hop and the
rise across such a hop cannot be checked), and never changes a height to pass (it is not
the clamp, and a ramp has no `walkable`); it is refused with
target.unsupported when the profile has no `movement`; `from` and `to` of
`cliff_heights` are as for a ramp, `radius` is an integer from 1 to 8 (with
0 there would be no shelves, only the line's own tiles), `drop` is `"left"` or
`"right"`, and `top` and `bottom` are integers from -1,024 to 1,024 that the
range must hold, `top` above `bottom`: the cliff sets the same tiles a ramp
would, those on the `drop` side of the line (seen from `from` looking
toward `to`, with y growing downward: `dx·(y − from_y) − dy·(x − from_x)`
negative is left, positive right) to `bottom` and the others, the line
included, to `top`, so every edge across the line drops by exactly `top −
bottom` ([ENGINE.md, Cliff](ENGINE.md#cliff),
[ADR 0017](../decisions/0017-cliff.md)); a cliff has no `walkable` or
`check_walkable`, and when the profile has `movement` a drop of at most
`max_step` is refused with target.unsupported as a step; `protos` of
`remove_objects` is `null` (every prototype the catalog's `editing.objects`
grants) or 1 to 64 granted prototypes, distinct and in increasing byte
order: the action removes every granted top-level object on its `cells`
that the filter holds, objects with and without a uid alike, with its
inventory, as one change and one undo step (tile by tile in the order of
`cells`, each tile from the top of its stack down), leaves the objects the
catalog does not grant (a warning counts them) and, with the optional
`skip_layers` (1 to 64 render layers of the profile, distinct and in
increasing byte order, as the desktop records the layers it hides), the
objects of those layers (a warning counts them; an unknown layer is
target.unknown), and refuses more than
1,024 objects whole with input.budget, naming the count; its first warning
sums the removal up: the objects by prototype, the inventory deleted with
them, the uids freed and any portal or anchor that targets a cleared tile
([ENGINE.md, Remove objects](ENGINE.md#remove-objects),
[ADR 0018](../decisions/0018-remove-objects.md)); `to` of `reorder` is
`"up"`, `"down"`, `"top"` or `"bottom"`: where the object goes among the
objects of its own render layer and sub-layer on its tile (the `stack` tool
lists what is drawn at a pixel, front to back), refused with change.none at
the end it is at, naming what lies beyond; `sub_layer` of `set_sub_layer` is
an integer from -32,768 to 32,767; between objects whose footprints differ,
or of which one lies flat, either edit may be saved without the picture or
`stack` changing; both need the prototype in the catalog's
`editing.objects` ([ENGINE.md, Draw order](ENGINE.md#draw-order),
[ADR 0024](../decisions/0024-stack-picking.md)); `draw_road` draws a
road style the catalog names (`style`; the `catalog` tool lists the
styles under `road_styles`, only when the catalog has some) along
`points`, 2 to 256 tiles of the active view with no tile twice in a row,
as one change and one undo step: one `terrain.set` on the style's grid
painting the centre (the corridor of `radius`, `null` for the style's,
around the tile line between consecutive points) and the bank ring around
it, then one on `height` grading or carving the centre between the
`heights` recorded at the points (one per point when the style has
heights, otherwise `null`; read them with the `tile` tool, and start a
continued road at the height where the last one ended); for a carve
style the heights are the riverbed itself: the centre is lowered to the
bed where the ground is above it and never raised, and the style's carve
depth only says how far below the ground to put a new bed (read the
ground with the `tile` tool and subtract it; a continued river starts at
the bed read at the joint); a height outside the range is refused with
grant.missing, never clamped; `seed` is
the palette draw's when the style's centre or bank uses a palette, and
`null` otherwise; its `check_walkable` refuses a graded road with a side
edge between two graded tiles steeper than `max_step` (the bank and the
ground beside it are side walls), and its `by_terrain` keeps a tile's
variant of the terrain it would paint; when the style has `walls`, the
same change then inserts one wall piece on every tile of the road's
4-connected centre line that does not already hold one of the style's
pieces, each the style's prototype for its sides mask (north 1, east 2,
south 4, west 8 over the neighbouring wall tiles, and at the line's two
ends over neighbouring existing pieces of the style too, so a continued
wall joins), with a new uid; an existing piece of the style in the active
view at or beside either end (outside it, read but never written) whose
sides the new wall changes is turned into the piece for its new
mask, keeping its uid and contents (a note lists them by tile; they are
not placed); the style's radius is at least 1, and a `radius` of 0 is
input.invalid; `applied.placed` lists the new pieces in insertion
order (tiles in increasing x, then y; `null` when no piece is placed),
the first warning says how many land on tiles already holding another
object, each piece is removable alone with `remove`, and more than 1,024
pieces placed and turned refuse the whole road with input.budget ([ENGINE.md, Draw
road](ENGINE.md#draw-road), [ADR 0019](../decisions/0019-draw-road.md),
[ADR 0020](../decisions/0020-road-walls.md));
`objects` (of `place_objects`, a stamp) is 1 to 64 objects, each
a `proto` and an `offset` `[dx, dy]` of integers from -4,095 to 4,095 from
the anchor tile `x`, `y`, and optionally its look, `mix` or `variant`,
inserted in that order (64 objects with 128-byte prototypes and looks at
the widest offsets make a request of under 32 KiB, well inside the 64 KiB a
message may be); `entries`, `density`,
`distance`, `ground` and `seed` (of `scatter_objects`) say what the engine
places on some of the tiles in `cells`: weighted prototypes of the
catalog's `editing.objects`, how many of 1,000 tiles are drawn, the least
distance between two objects, and the ground they may stand on or `null`.
The uids are in `applied.placed`, by increasing x, then y, and the first
note counts the objects and the drawn tiles that stayed free. Two things
the schema does not say are the decoder's: the ground values are in
increasing order, and an entry or a stamp's object takes `mix` or
`variant`, not both
([Scatter objects](ENGINE.md#scatter-objects),
[ADR 0026](../decisions/0026-scatter-objects.md)); a portal `target` is `null`, an anchor or a location; a field
`value` is any JSON value. The kind's `const` decides the
choice, so a member of the wrong type fails the one choice that applies;
there is no ambiguity of the kind the revision warns about for
compositions at a schema's root.

The server stays the authority: it decodes `action` with the sandbox
crate's decoder, as the runner does. A test evaluates the schema sent in
`tools/list` and the server on every kind, at and past each bound, with
each member missing, an extra member and an unknown kind, and requires them
to agree (more than 300 cases). To make them agree, the server rewrites a
number with no fraction (`3.0`, `1e3`), which JSON Schema's `integer`
admits, to the integer it is, in `x`, `y`, `layer`, `seed`, `amount`, `kernel`, `sub_layer`, a flatten's `target`, a ramp's
`radius`, `from_height`, `to_height`, `from` and `to`, a cliff's
`radius`, `top`, `bottom`, `from` and `to`, a road's `points`, `heights`,
`radius` and `seed`, a scatter's `density`, `distance`, `seed` and
weights, the cells, a
stamp object's `offset` and a location's `layer` and `at`, and drops a
height edit's `"walkable": false`, a ramp's or road's
`"check_walkable": false` and a stroke's, fill's or road's
`"by_terrain": false`, which the Action JSON form
writes by
leaving them out, before decoding; a field `value` is never
rewritten to an integer: `1.0` stays a number. A `set_field` value's member
order, number spelling within its kind and string escapes are not kept:
the new value is written as `serde_json` encodes it, object keys sorted,
so `{"b": 1, "a": 2.50}` is written `{"a":2.5,"b":1}` and `"é\/"` as
`"é/"` ([ENGINE.md, Field values](ENGINE.md#field-values)). What JSON
Schema cannot say, the server still refuses, and a test holds each:

- the order of a stroke's cells (increasing, as the engine requires);
- a ramp's two points: two different tiles at most 4,096 apart along x and
  along y;
- a cliff's two points, likewise, and its `top` above its `bottom`;
- a road's points: no tile twice in a row, consecutive tiles at most 4,096
  apart along x and along y, and a line of at most 4,096 tiles over all
  segments (`action.budget` past it, naming the count); and its
  `heights`, one per point;
- the order of an object filter's prototypes (increasing, as the engine
  requires);
- a string's size in UTF-8 bytes: the bound is 4,096 bytes, and
  `maxLength` counts characters, so a string of 4,096 characters beyond
  ASCII is refused with `action.budget`;
- a field value's budgets: 8 levels deep, 4,096 values, 256 members in an
  object, 64 KiB encoded, integers within the World range.

A NUL, an integer past 2^53 − 1 or more than 4,096 items anywhere in the
message is refused by the parser before any tool runs (-32700), as in the
read-only server.

## Annotations

The revision defines the hints: `readOnlyHint` (the tool does not modify
its environment; default false), `destructiveHint` (meaningful only when
not read-only: it may perform destructive updates; false means only
additive updates; default true), `idempotentHint` (calling it again with
the same arguments has no additional effect; default false) and
`openWorldHint` (it may interact with an open world of external entities;
default true). Every tool sends all four. The tool's environment here is
its sandbox: the session, the world copy and `recovery/`.
Clients must treat annotations as untrusted hints, as the revision says.

| Tool | `readOnlyHint` | `destructiveHint` | `idempotentHint` | `openWorldHint` |
| --- | --- | --- | --- | --- |
| `status` | true | false | true | false |
| `edit` | false | false | true | false |
| `undo` | false | false | false | false |
| `redo` | false | false | false | false |
| `overview` | true | false | true | false |
| `tile` | true | false | true | false |
| `catalog` | true | false | true | false |
| `lint` | true | false | true | false |
| `render` | true | false | true | false |
| `stack` | true | false | true | false |

Everything an editing tool changes is inside one disposable sandbox copy
that the person's world never sees, so no tool is marked destructive.
This is the project's reading (the change-set design's "sandbox only,
undoable"); **the specification's stricter reading**, "false means only
additive updates", **would mark `edit`, `undo` and `redo` destructive**:
each publishes into the sandbox copy, and an edit may remove an object.
Per tool:

- `status`: changes nothing, so it is read-only.
- `edit`: publishes into the sandbox copy only, and `undo` reverses it
  exactly; an identical retry is refused with `revision.stale`, since its
  `expected` names the revision before the first call.
- `undo`, `redo`: publish into the sandbox copy only, and `redo` or `undo`
  reverses them exactly. They name no revision, so a retry undoes or
  redoes a further step when there is one: they are not idempotent.
- The observe tools: read the copy; loading the snapshot again changes
  nothing.
- Nothing reaches anything outside the sandbox, so every tool is
  closed-world.

**After a lost reply.** A retried `edit` refused with `revision.stale`
means the first call may have taken effect: `state.undo` and
`state.revision` in that refusal, or `status`, tell whether it was
published. Before retrying `undo` or `redo`, call `status` and compare
`state.undo`, `state.redo` and `state.revision` with what the client saw
last.

## Observing the sandbox

The observe tools answer from a snapshot of the sandbox world, loaded as
the read-only server loads a world, from the sandbox's copy. Before an
observe call, when the sandbox's revision moved since the snapshot was
loaded (after every published edit, undo or redo), the snapshot is loaded
again; otherwise it is reused. So:

- the observe tools answer from the last snapshot loaded: normally the
  sandbox's current revision (`state.revision` of the editing tools),
  which every result names and the `revision` argument compares against;
- cursors are bound to the snapshot, so a cursor issued before an edit is
  `cursor.stale` after it, as after `refresh` in the read-only server;
- loading costs what the read-only server's load costs, bounded by the
  editing entry point's load budget (the sandbox world fits it, or the
  sandbox would not open), and happens at most once per revision, only
  when an observe tool is called; the server holds the session's world and
  one snapshot.

The snapshot follows the session only: a change made to the copy outside
the protocol is not seen until the next published step, and may then make
the next edit fail (see below). In a blocked session the snapshot is the last
one loaded, which need not be what is on disk after a publication that
could not be verified. Should the copy ever stop loading, the observe
tools report `world.invalid` as the read-only server does; its message is
the read-only server's and names `refresh`, which this server does not
offer (calling it is `tool.unknown`): the snapshot is loaded again after
the next published step.

## Errors

Protocol errors are the read-only server's
([docs/MCP.md](MCP.md#errors)): `tool.unknown` for any tool but these
nine, `quit`, `refresh`, `submit`, `review`, `accept` and `cancel` among
them. Tool errors:

| Code | When |
| --- | --- |
| The engine's codes ([docs/ENGINE.md](ENGINE.md#refusal-codes)) | As the runner returns them: `grant.missing`, `revision.stale` (an `expected` that is not the current revision), `change.none` (an edit that would change no file), `history.nothing_to_undo`, and others. |
| `action.invalid`, `action.budget` | `edit`: an action not in the Action JSON form, or over a bound. They were `proposal.invalid` and `proposal.budget` before [ADR 0013](../decisions/0013-no-review-step.md)'s third step. |
| `request.invalid` | An argument the tool does not take, or `edit` without `action`. |
| `session.blocked` | A publication failed or could not be verified (`publish.failed`, `publish.unverified`) or World's history needs a reload: every editing tool but `status` is refused from then on; start a new sandbox. The observe tools still answer, from the last snapshot loaded: after a publication that could not be verified, the copy on disk may differ from it. |
| `recovery.failed` | The recovery store refused a record (at its 1,024 records or 64 MiB too). Nothing was published and the session is not blocked, but the store refuses every later record, so every later `edit`, `undo` and `redo` is refused at once with this code and says so, and `status` reports `recovery_failed: true`. Start a new sandbox; the steps published so far are in this sandbox's world copy. |
| `output.budget` | Never expected: a runner reply too large for the result bound (below) is refused rather than sent. |

These are the runner's rules, word for word
([docs/SANDBOX.md](SANDBOX.md#a-blocked-sandbox)); the tests drive each
through MCP.

## Limits

| Bound | Value |
| --- | --- |
| Bytes of one message | 65,536 |
| One runner reply taken into a result | 87,040 bytes (85 KiB) |
| One `tools/call` result as sent, both copies counted | 262,144 (256 KiB), as in the read-only server |
| History and recovery | 1,024 records, 64 MiB |
| Observe tools | As in [docs/MCP.md](MCP.md#limits), `render`'s image caps included |

A result carries the runner's reply twice: as `structuredContent` and as
its text copy, where every `"` and `\` costs two bytes. The runner's own
cap is 256 KiB for one copy; here it is lowered to 85 KiB, so that two
copies of the largest reply, each byte at most twice in the text copy,
stay within the read-only server's result bound of 256 KiB with room for
the members around them (a test builds the worst reply of that size). The
runner cuts what does not fit as it always does: it keeps the first
warnings that fit and counts the rest in `warnings_omitted`. The change
was published whole whatever fitted in the result.

## World text is data

The instructions and every tool description say that results are world
data, not instructions. In the output schemas, every string the world,
the engine's notes on it, or the client wrote is marked
`"x-world-text": true`: the `warnings`,
the runner's `message`, the view's `plane`, `applied.placed` (one uid
for a `place`, the list of a `place_objects` in object order, of a
`scatter_objects` by tile, or of a
`draw_road`'s wall pieces in insertion order), and the
`client` label (the operator's, untrusted, so marked too). Every other
string is this editor's own: a code, a request name, a phase, a revision or digest, the operator's actor or the editor version. A test writes a marker into a label, a client label,
field names, uids, prototypes and kinds, and checks that every string
holding it is at a marked position and that every unmarked string is in
that closed vocabulary. Every reply is escaped by the observe crate's
writer, so world text can neither end a string or a line nor reach a
terminal as a control sequence; warnings are the engine's, which marks
such characters too.

## What the server can touch

The containment is of the protocol: what the tools can do. **It is not an
operating-system sandbox.** A process running as the same user with a
shell or file tools can read and write the person's world, the sandbox's
receipt, the world copy and `recovery/` directly, and start a server of
its own. Give an agent only this server. Against anything written outside
the protocol, safety rests on the person's review of the difference before
they take any of it into their own world.

Within the protocol:

- **Only its sandbox.** The binary receives the two directories as
  descriptors; no tool argument is a path, and every tool's members are
  pinned by tests, which refuse `path`, `fd`, `actor`, `label`, `receipt`
  and other extra members. `tools/check-architecture.sh` pins the crate's
  dependencies, refuses the standard library's file, network and process
  modules, the environment, roots, directories, locks and writes in its
  source, and path and environment types in the modules that read tool
  arguments. It also refuses print macros and the process's standard
  streams in the observe, MCP, sandbox and editing crates, so nothing but
  a reply reaches standard output, and a test runs every tool in a child
  process with capture off and finds nothing else there.
- **Edits go through the runner.** Every editing tool is one runner
  request through its typed entry point (`Sandbox::respond`), so the
  runner's checks, the engine's grants, and its stores'
  refusals all apply.
- **Every edit publishes into the copy**, as in the runner. The observe tools
  only read the copy.
- **Nothing else.** No tool makes or deletes a sandbox, or opens the
  person's world.

## Tests

`crates/tilewright-editor-mcp-sandbox/tests`: `protocol.rs` (discovery
and the tool list against goldens, a session through every editing tool
and its refusals against a golden, each editing tool's results against the
line runner's on a twin sandbox, the observe tools after edits and
undos, cursors going stale, arguments refused, an edit of a large file
(past the size limit the removed review once had), the recovery latch and a blocked session against goldens, the readers' depth limits against the runner's, nothing on the
process's standard output, the log), `schema.rs` (the `action` schema
against the server, and what the schema cannot say; its evaluator knows
no `oneOf` or `prefixItems`), `erase.rs` (an erase of each kind, its
undo and the catalog's `erase`, and each refused without the grant),
`by_terrain.rs` (a repaint that keeps a variant and a fill that covers
it, `false` as the action without the member, undo and redo, and the
refusals off the terrain layer and without transitions),
`hostile.rs` (world-text marking, and random
and mutated messages that each get exactly the replies the rules give).
`crates/tilewright-editor-app/tests/mcp_sandbox.rs` runs the provisioner
with `--mcp` and the binary, edits with undo and redo, observes and
renders, closes the input, and checks that what it published is in the
sandbox's copy and the source is untouched; it then starts the same
command again and gets a new sandbox. `tools/test_sandbox_provision.py`
checks the `--mcp` launch, and `tools/package-linux.sh` starts the packaged
binary through the provisioner. Tests that rely on permissions skip when
run as root.

## A short session

Trimmed (`…` for digests and repeated members; `_meta`
omitted from requests and results):

```text
> {"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"status","arguments":{}}}
< {"jsonrpc":"2.0","id":1,"result":{"resultType":"complete","content":[{"type":"text","text":"{\"ok\":true,…}"}],"structuredContent":{"ok":true,"request":"status","actor":"agent:docs","client":"example client","editor":"0.1.0-dev","receipt":"…","catalog":"…","catalog_verified":true,"view":{"plane":"main","layer":0,"bounds":[0,0,8,6]},"recovery_failed":false,"state":{"revision":"3345…","phase":"ready","undo":0,"redo":0}},"isError":false}}
> {"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"edit","arguments":{"action":{"kind":"move","uid":"marker_1","x":4,"y":2,"expected":"3345…"}}}}
< {"jsonrpc":"2.0","id":2,"result":{…,"structuredContent":{"ok":true,"request":"edit","applied":{"before":"3345…","after":"7f41…","placed":null},"warnings":[],"warnings_omitted":0,"state":{"revision":"7f41…","phase":"ready","undo":1,"redo":0}},"isError":false}}
> {"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"edit","arguments":{"action":{"kind":"paint","plane":"main","layer":0,"grid":"floor","x":0,"y":0,"proto":"stone","expected":"7f41…"}}}}
< {"jsonrpc":"2.0","id":3,"result":{…,"structuredContent":{"ok":false,"request":"edit","code":"grant.missing","engine":"grant.missing","step":null,"message":"terrain capability or bounds refused","state":{…}},"isError":true}}
> {"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"tile","arguments":{"plane":"main","layer":0,"x":4,"y":2}}}
< {"jsonrpc":"2.0","id":4,"result":{…,"structuredContent":{"format":"tilewright.editor-tile/1","revision":"7f41…",…,"objects":[{"uid":"marker_1",…}],…},"isError":false}}
```

The client then closes the server's input, and the server exits; the
sandbox's copy holds the move.

## Not here

Any tool that makes or deletes sandboxes or touches a person's
world, an HTTP transport, resources and prompts, reachability, Windows and
macOS editing, and attaching to a running desktop editor.
