# Read-only commands

The `tilewright-editor` binary answers six read-only questions about a world
without opening a window or an editing session: `overview`, `tile`,
`catalog`, `lint`, `render` (issue #57) and `stack`. The MCP server's
observe tools ([docs/MCP.md](MCP.md)) return the same reports, with their
long lists paged, and `render`'s image in the reply. `render` is the only one that writes,
and it writes one new file, and refuses any output path it can see is
inside the world; the cases it cannot see are listed under
[What it writes](#what-it-writes). They are tested on Linux and Windows in CI; macOS is
expected to work, since nothing in them is platform-specific, but no CI job
builds or tests it. Editing stays Linux-only.

```sh
tilewright-editor overview [--json] ROOT
tilewright-editor tile [--json] ROOT PLANE LAYER X Y
tilewright-editor catalog [--json] [--match TEXT] ROOT
tilewright-editor lint [--json] ROOT
tilewright-editor render [--json] --out FILE [--region X Y W H] [--scale N]
                         [--hide-layers NAME[,NAME...]] [--rotation DEGREES]
                         [--clock MILLIS] ROOT
tilewright-editor stack [--json] --pixel X Y [--region X Y W H] [--scale N]
                        [--hide-layers NAME[,NAME...]] [--rotation DEGREES]
                        [--clock MILLIS] ROOT
```

`ROOT` is a world source root, the directory holding `world.jsonc`, given as
a path the way `open ROOT` takes it (it need not be UTF-8). This and every
later command spell it the same way: a positional `ROOT` right after the
command. Options (`--json`, `--match TEXT`, `--out FILE`, `--pixel X Y`, `--region X Y W H`,
`--scale N`, `--hide-layers NAME[,NAME...]`, `--rotation DEGREES`, `--clock MILLIS`) may come anywhere after the command, each at most once; an
argument starting with `--` is always an option, so a root cannot start with
`--`, and `--match`, `--out` and `--hide-layers` refuse a value that starts with `--` (a usage
error, so `catalog --match --json ROOT` is not a search for `--json`). `LAYER` is
a spatial layer (32-bit) and `X Y` are plane tile coordinates (64-bit).

## Read-only by construction

`overview`, `tile` and `catalog` open the world with `WorldDocument::open`
(World's default load bounds), so they can describe a world the editing
entry point refuses as over its load budget. `lint` first opens it with the
editing entry point's budget (`WorldDocument::open_prototype`). If that
succeeds, its World is the one the default load gives: both loads read the
same files with the same parser and validation, and limits can only refuse
a world, never change one (a test compares the two Worlds). If it fails and
the default load succeeds, the budget alone refused the world: lint reports
`world.over_editor_budget` and its other findings come from the default
load. If both fail, the default load's diagnostics are the load failure, as
for every other command. The two loads are not atomic: a tree changed
between them can give a budget finding for a different tree than the
revision the report names. Each command then opens the editor catalog,
`preview.jsonc`, with the preview loader.
Nothing else is opened: no session, recovery store, provisioned copy,
transaction or publication. The crate that builds the reports,
`tilewright-editor-observe`, never constructs a `Session` and has no direct
dependency on the transaction, history or recovery crates (it reaches them
only through the ui crate, for the functions the desktop editor draws from).
`tools/check-architecture.sh` pins its direct dependencies and fails if its
non-test sources name `Session`, `History`, a recovery store, the
transaction or recovery crates, or provisioning, or if they name a World
root, directory or lock, resolve a path, call a method or function that
opens a directory, writes, locks, renames or removes, or name the standard
library's file, network or process modules or file types however they are
imported (the exact list is in [docs/MCP.md](MCP.md#read-only-by-construction);
these are text searches, not a proof). The crate
opens no file for writing: `render` gets pixels from it, and the binary
encodes them and writes the one new file `--out` names, refusing any output
path it can see is inside the world (see [What it writes](#what-it-writes)
for the cases it cannot see). A
test runs every printing command in both forms on a copy of the neutral
sample and checks that every file, its bytes, its permissions and its
modification time are unchanged and that no entry appears beside the world;
another does the same for `render`, on success (where the one new file
outside the world is the only change) and for every refusal.

## World text is data

Ids, names, titles, versions, field values and loader messages come from
the world. In both forms they are values, never member names or structure:

- `--json` prints one JSON document on stdout. Every escaped character (the
  set below) is written as a `\u` escape, as a UTF-16 surrogate pair above
  U+FFFF, so the document is safe to print as it is and parses with any
  strict JSON parser. Integers are JSON integers.
- Without `--json`, the same document prints as indented `name: value` lines.
  Each value is one escaped field, every escaped character written as its
  `\u{...}` escape: a world value cannot add or forge a line, move the
  cursor, retitle the terminal, reorder text or hide characters.

The escaped set (`node::escaped` in the observe crate) is every control
character (C0, DEL and C1); U+2028 and U+2029; the bidirectional formatting
characters U+061C, U+200E, U+200F, U+202A to U+202E and U+2066 to U+2069;
and the invisible or format characters U+00AD, U+034F, the Hangul fillers
U+115F, U+1160, U+3164 and U+FFA0, U+17B4, U+17B5, U+180E, U+200B to U+200F,
U+2060 to U+206F, U+FEFF, U+FFF0 to U+FFFB, the shorthand format controls
U+1BCA0 to U+1BCA3, the musical formatting characters U+1D173 to U+1D17A,
and U+E0000 to U+E0FFF (the tag characters and the unassigned
default-ignorable code points around them) except the variation selectors
U+E0100 to U+E01EF. Variation selectors (also U+FE00 to U+FE0F) are not
escaped.

The text form is for people. It is not unambiguous, so scripts and agents
parse `--json`:

- a null value and the string `none` both print `none` (and `(none)`, an
  empty list or object, is also what a string `(none)` prints);
- a backslash is printed as itself, so world text holding the characters
  `\u{1b}` prints exactly like an escaped ESC;
- an empty string prints `""`, as does the two-character string `""`.

Readers that pass world text on, to a person or to a model, should label it
as data: a field value that reads like an instruction is still only a value.

## Output shapes

Every document starts with `format` and, except for refusals and load
failures, `revision`: the World revision (SHA-256 of the files the load read)
it describes. Shapes are stable within a format version; a later version adds
members or changes the tag.

The `catalog` member reports the editor catalog: `status` is `absent` (no
`preview.jsonc`), `invalid` (with the loader's `problem`) or `loaded`. A
loaded catalog that contains project art (catalog format 2 resources with
the license `project`; see [Project art](OFFLINE-PROTOTYPE.md#project-art))
also has `project_art`: `{"resources": N}`, the number of such resources,
drawn in the view or not. The member is absent otherwise, so reports of
other worlds are unchanged. Every report with a `catalog` member has it:
`overview`, `tile`, `catalog`, `lint`, `render` and `stack`.

- `tilewright.editor-overview/1`: `profile` (id, version, projection, render
  and ground layers, terrain layer, terrains, layer height, and `movement`
  only when the profile has movement limits), `definitions`,
  `plane_count`, `planes` (each with title, kind, chunk size, default zone,
  counts of zones, anchors, stairwells, chunks, placed objects, carried
  inventory objects and portals, and per spatial layer its chunk count and
  the tile bounds `[x, y, width, height]` its chunks cover, or null when those
  do not fit in 64 bits), and `catalog`:
  the view (plane, layer, bounds), presentation, how many view tiles have a
  zone and how many each zone holds, prototype and resource counts, and
  `grants`: per-uid moves and fields, terrain grids and values (with
  `erase: true` on a grid that grants erasing, and no such member
  otherwise),
  per-prototype object entries (layer, fields, default field names,
  portal), and the zone and anchor flags.
  `profile.movement` is `{"max_step": N, "fall_unit": N}`, the profile's
  numbers as stored; the member is absent when the profile has none, so
  reports of other worlds are unchanged. World's reference rule (FORMAT.md
  section 5.1, World 0.2.6) says what they mean: side neighbours on one
  layer, a climb of more than `max_step` blocked, a larger drop a fall of
  `ceil(drop / fall_unit)`. The read-only tools report the numbers only and
  judge no edge; the desktop's height tint marks blocked edges and falls by
  that rule ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#slope-and-fall-marks)),
  and no lint finding uses it yet.
- `tilewright.editor-tile/1`: `tile`, `chunk` (path and chunk coordinates, or
  null), `ground` per grid, `height` (the tile's stored height, relative to
  its layer; 0 in a chunk without a height grid, null when the chunk does
  not exist), `zone` (id, whether it is the plane
  default, path innermost first, display name), `catalog.in_view`, `objects`
  on the tile in source order (uid, prototype, render layer, sub-layer, z,
  `look` only for an object whose prototype has variants (`mix`, the mix
  that picks, or `null` when the object names its variant, and `variant`,
  the one it has there; [Looks](OFFLINE-PROTOTYPE.md#looks)),
  field overrides with their kind, portal target, direct inventory entries,
  carried objects at any depth, whether it has `custom` data, and `allowed`:
  what the catalog lets the author do in the catalog's view (the edit area's
  default, [ADR 0011](../decisions/0011-view-window-and-edit-area.md)): move, delete,
  portal and the editable field names), `anchors` on the tile with how many
  portals name each, and `arrivals`: objects anywhere whose portal leads to
  the tile, by location or through an anchor on it.
- `tilewright.editor-catalog/1`: `match`, `prototypes` (resource, anchor,
  `pivot`, `scale` and `footprint` each only when the entry sets it
  ([Sprite placement](OFFLINE-PROTOTYPE.md#sprite-placement)), `facing`
  only when it sets one (`field`, `resources` as `{value, resource}` in
  byte order, a value mapped to an animation with `animation` in place of
  `resource`, and `order` when given;
  [Facings](OFFLINE-PROTOTYPE.md#facings-and-view-rotation)),
  `world_variants` only for a prototype with variants (the ids of its
  `variants` and `mixes`) and then `variants` when the entry maps art for
  them (`variant` with `resource` or `animation`;
  [Looks](OFFLINE-PROTOTYPE.md#looks)), `animation`
  only when it sets one (`mode`, `sync`, `frames`, the frame count, and
  `period_millis`, or `null` when it never changes frame;
  [Animation](OFFLINE-PROTOTYPE.md#animation)), whether
  placeable, and for placeable ones their layer, fields, default
  field names and portal flag, plus the terrain grids that offer them),
  `terrain_palette` (grid and value, and, for a value in one of the
  world's terrains, `terrain`, that terrain's id, with `variant: true` when
  the value is not the terrain's first prototype; like any world text a
  `terrain` longer than 256 characters would be followed by
  `terrain_clipped: true`, which a terrain id, at most 128 characters,
  never is) and `zone_palette` (id and display
  name) of the view's plane, and, only when the catalog has at least one
  palette in `editing.palettes` (not for an empty list), `palettes` (name, grid and `entries`, each a value and
  its weight), and, only when the catalog has `editing.heights`, `heights`
  (`min` and `max`, the range of heights the editor may write; `--match`
  does not filter it), and, only when some `editing.terrain` entry has
  `erase: true`, `erase` (the grids an edit may erase, writing no terrain,
  [ADR 0014](../decisions/0014-erase.md); `--match` does not filter it),
  and, only when the catalog has at least one style in
  `editing.road_styles`, `road_styles` and `road_styles_more` (each style
  as the catalog writes it: `name`, `grid`, `center` with `value` or
  `palette`, `radius`, `bank` with `value` or `palette` and `width`, or
  `null`, `heights`, `"none"`, `"grade"` or `{"carve": depth}`, and
  `walls`, `{"pieces": {"1": proto, ..., "15": proto}}` in mask order or
  `null`; [ADR 0019](../decisions/0019-draw-road.md),
  [ADR 0020](../decisions/0020-road-walls.md)). `--match TEXT` keeps entries whose id (a palette's or road style's name)
  contains `TEXT`, ignoring case, exactly as the desktop Place palette
  filter does; it takes at most 64 bytes.
- `tilewright.editor-lint/1`: `counts` by severity and `findings`, each with a
  stable `code`, a `severity`, a `location` (some of `path`, `plane`,
  `layer`, `tile`, `uid`, `carried`, `anchor`, `zone`, `grid`, `codes`,
  `resources`, `prototype`, `facing`, `frame`, `resource`), a `message`
  this editor wrote and a `detail` quoting the loader when there is one.
- `tilewright.editor-load-failure/1`: `problems` and `diagnostics` (path,
  line, column, byte span, code and message), when the world does not load.
- `tilewright.editor-render/1`: `catalog` (status, view, presentation),
  `image` (plane, layer, `region` `[x, y, width, height]`, `tiles`, `scale`,
  `width` and `height` in pixels of the image written, and `mark_rows` when
  the image carries the project-art mark: its last `mark_rows` rows are the
  mark, and `height` counts them; on an image widened for the mark also
  `mark_columns`, its last columns, which `width` counts; and
  `hidden_layers`, the render layers `--hide-layers` left out, in the
  profile's render-layer order, only when it is given; and `rotation`, the
  view's clockwise turn in degrees, only when it is not 0; and `clock`, the
  view clock in milliseconds, only when it is not 0), `diagnostics` (the notes the preview adds
  when it prepares the region, each a `code` and a `message`) and `png`
  (`bytes`, and `sha256` of the file written). The report never names the
  output path.
- `tilewright.editor-stack/1`: `catalog` and `image` as in
  `tilewright.editor-render/1`, for the image `render` would draw; `pixel`
  (`[x, y]`); and `stack`, what is drawn there, front to back, at most 64,
  with `stack_more`. An entry's `kind` is `object` (`uid`, `proto`, `tile`
  (the head tile, `[x, y]`), `render_layer`, `sub_layer`, `z`) or `ground`
  (`grid`, `tile` and `value`, the stored value, null where none is stored
  and a terrain transition drew it).
- `tilewright.editor-refusal/1` (with `--json` only): `code` and `message`.
  A refusal's message is this editor's text, never world text. `render`'s
  write failure (exit 5) prints one too, with code `output.write`.

## Lint findings

Lint reports what the editor's existing checks find, nothing more. World's
own diagnostics come with a world that does not load. Reachability is not
checked: World's movement rule judges steps and falls between side
neighbours, not where anything can stand or go, which is the game's.

Severities are defined by the desktop editor's entry points:

- `open ROOT` and these read-only commands need only World to load the
  world; they do not need the catalog.
- `window` opens no world.
- The editing entry point, `prototype`, which the provisioning helper
  starts on a private copy, opens the world with the prototype load budget
  (`tilewright_editor_document::prototype_load_options`: at most 65,536
  files, 131,072 directory entries and 64 MiB read, 1 MiB per document;
  the repository's `docs/LARGE-WORLDS.md` gives the reasons), then requires
  `preview.jsonc` to load and the catalog's view to be prepared.
- Before that, the provisioning helper (`tools/provision-prototype.py`)
  copies the whole tree with limits of its own: at most 131,072 directory
  entries and 131,072 regular files, 1 GiB in total and a directory depth of
  32, and it refuses links and special files. Lint does not check these:
  these commands read only through the World loader, which sees World's
  files and none of the helper's tree walk.

An **error** means the editing entry point cannot open or show the world as
it is; `lint` then exits 1. A **warning** is probably a mistake, but the
editing entry point opens the world. **Info** is worth knowing; nothing is
wrong.

| Code | Severity | Meaning |
|---|---|---|
| `world.over_editor_budget` | error | The prototype load budget refuses the world, which loads with World's default bounds. `location.codes` lists World's diagnostic codes for the budgeted load as World reported them, such as `source.budget` and the `source.missing_file` of the files it then left unread. |
| `catalog.absent` | error | The world has no `preview.jsonc`. The editing entry point cannot open it; `open ROOT` and these commands can. |
| `catalog.invalid` | error | `preview.jsonc` is there but does not load. |
| `preview.unprepared` | error | The catalog's view cannot be prepared for display, for example an object in it with no render layer. |
| `catalog.heights_undrawable` | warning | The catalog's `editing.heights` lets neighbouring tiles lie further apart than the preview can bend its isometric ground art over at the largest zoom (8, or for art too large to draw flat there, the largest zoom at which it draws flat); see below. The message gives the zoom, both numbers and a range that can be bent; `location.resources` lists the ground resources of the tightest art size, in id order (empty when the limit is the tile-picking art). |
| `catalog.stamp_unplaceable` | warning | No tile of the view can anchor a stamp in the catalog's `editing.stamps` with every object inside the view, as listed or turned (a mirror changes nothing here), so it can never be put down whole: the editor anchors a stamp on a clicked view tile and refuses one any of whose objects lands outside the view. On each axis of size `s` its offsets from `lo` to `hi` need `hi - lo + 1 <= s`, `lo >= -(s - 1)` and `hi <= s - 1`. `location.stamp` names it; the message gives the view's size and the offsets' range. A malformed `editing.stamps` is `catalog.invalid`, with the loader's message naming the stamp and object. |
| `catalog.project_art` | info | The catalog contains project art: resources with the license `project`, under the project's own license. The message gives their number; every image the editor makes of the world is marked (see [render](#render)). |
| `preview.placeholder-art` | warning | Objects or terrain tiles of the view use prototypes the catalog does not map, so they are drawn with placeholder art ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#placeholder-art)). The message gives the counts and the first 8 prototypes in byte order. |
| `catalog.broken_art` | warning | Art files of the catalog are missing, unreadable or do not match their entries, so the editor draws placeholder art wherever they appear ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#placeholder-art)). Lint reads and checks every resource the catalog lists, whatever any view draws, and keeps none loaded. The message gives the counts; `location.files` lists the first 8 paths in byte order, each with its `reason`, in fixed words. It replaces `render`'s per-view `preview.broken-art` note in lint. |
| `catalog.oversized_art` | warning | Standing prototypes whose art's larger side times its `scale` passes the renderer's 8,191-pixel quad span at the largest zoom, 8, so views that draw them cannot be shown at that zoom ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#sprite-placement)). `location.prototypes` lists the first 8. |
| `catalog.facing_unmapped` | warning | Prototypes whose catalog `facing` has an `order` that turns with the view (2, 4 or 8 values) while some value in it has no art, so a turned view draws their default art there ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#facings-and-view-rotation)). `location.prototypes` lists the first 8. |
| `catalog.variant_unmapped` | warning | Prototypes with variants of which some have no art in the entry's `variants` member, so objects of those variants draw the prototype's default art ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#looks)). Prototypes whose entry has a `facing` are left out: their art follows the facing. `location.prototypes` lists the first 8. |
| `catalog.animation_frame_broken` | warning | A catalog animation (a prototype's own, a facing value's or a variant's) has a frame whose art cannot be used, so objects that draw it are drawn with placeholder art, unanimated ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#animation)). One finding per animation: `location.prototype`, `location.facing` (the facing value, or `null`), `location.variant` (only for a variant's animation), `location.frame`, the first such frame from 0, and `location.resource`; `catalog.broken_art` lists the file. |
| `catalog.animation_still` | warning | A catalog animation lists several frames but none has a duration (`millis`), so only frame 0 ever shows ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#animation)). `location.prototype`, `location.facing` and `location.frame` (1, the first frame never shown). A one-frame animation is a still by design and is not reported. |
| `preview.facing-default` | warning | Placed objects of the view whose prototype has a catalog `facing` have no value in its field, or a value without art, so they are drawn with the prototype's default art ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#facings-and-view-rotation)). The message gives the count. |
| `preview.variant-default` | warning | Placed objects of the view have a variant without art, while their prototype's catalog entry maps art for others, so they are drawn with the prototype's default art ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#looks)). The message gives the count. |
| `preview.ground-z-ignored` | warning | Placed objects of the view whose art is anchored `ground` have a nonzero `z`. The renderer draws ground on its tile, so the preview ignores their `z` ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#sprite-placement)). The message gives the count. |
| `preview.*` (others) | info | A note the preview adds when it prepares the view, such as `preview.effects-neutral`. |
| `portal.target_own_tile` | warning | A portal leads to the tile its object stands on. |
| `portal.target_no_chunk` | warning | A location target is in a map chunk that does not exist. |
| `portal.target_no_ground` | warning | A location target has no ground on the pick grid. |
| `anchor.unreferenced` | info | No portal names the anchor. |
| `zone.unused` | info | No tile, chunk palette or child zone uses the zone and it is not the plane default. |

`catalog.heights_undrawable` is decided from the catalog alone. The
renderer draws a bent isometric tile as a mesh over its corner heights,
the means of its 3 x 3 neighbourhood, and refuses the whole view when a
mesh quad spans more than its scene's largest dimension (8,192 pixels,
less one). That span depends on the art's size, the diamond, the zoom and
the differences between those heights, not on the window or on where the
tile lies, and it grows linearly with the zoom. So lint compiles one tile
of each size of ground art the catalog's prototypes draw (used or not,
and the diamond-sized tile-picking art), with the renderer itself, under
every pattern of its neighbourhood at the two ends of the grant, where 0
always counts as an end because tiles without a height have 0. It does so
at the largest zoom, 8, or, for art too large to draw even flat at 8 (a
side over about 1,023 pixels), at the largest zoom at which it draws flat,
which the message gives rounded down to hundredths. Above that zoom a flat
tile of the art does not draw; a bent tile is 16 smaller quads, so a view
in which every tile of the art is bent can draw at higher zooms, and such
views are not covered. When a pattern cannot be drawn, lint finds the largest difference
that can: tile by tile, heights at most that far apart can be bent at
that zoom and every lower one. For 32 x 32 ground art on a 32 x 16 diamond
(the neutral sample's art, made isometric) it is 921, from -460 to 461 for
example; ADR 0006 has a table. Only the tightest art size is named; other
art may fall short too. The warning does not cover the scene's quad and
raster-sample budgets, which count the whole view and depend on the window
and on how many tiles are bent, so a whole view within the range can still
be refused. A catalog without `editing.heights`, and any top-down one, has
no such finding.

The portal checks are the ones the desktop shows as notes after a portal
is edited; the pick grid is the first grid the catalog grants terrain editing
on, else the profile's first ground grid. A portal carried in an inventory
is checked from the tile of the placed object that carries it.

## render

`render` draws a region of the editor catalog's view with the CPU reference
renderer, the renderer every pick mask and the scripted demo's evidence come
from, and writes it as an RGBA PNG.

- **What it draws.** The World scene only: ground and placed objects of the
  view's plane and layer, as the desktop editor draws them, on its dark clear
  colour. No cell overlay, zone tint, marker, selection or interface. The
  world's art is drawn as it is; the renderer draws no text.
- **Project art.** When the catalog contains project art (catalog format 2
  resources with the license `project`), the image carries the project-art
  mark: rows added below the drawn view, never drawn over it, a dark
  separator and an amber band reading `PROJECT ART: CHECK ITS LICENSE
  BEFORE SHARING` (`PROJECT ART` on an image narrower than 276 pixels), in
  a fixed bitmap font scaled with the image width (12, 24, 36 or 48 rows).
  A narrow render, such as one tile, is narrower than the 72 pixels
  `PROJECT ART` needs: the marked image is then widened to 72 pixels with
  band-coloured columns right of the drawn view, its full height, so the
  text is always whole. The drawn view's pixels and coordinates are those of
  the unmarked image, at the top left. The report's `catalog.project_art`
  gives the number of project resources; `image.width` and `image.height`
  are the marked image's, and `image.mark_rows` and `image.mark_columns`
  (only when columns were added) name the mark's rows and columns.
  The marked image must keep within the bounds below. The mark depends on
  the catalog, not on what the region draws: a region with no project art
  in it is marked too. The art is under the project's own license; checking
  it before sharing the file is the user's responsibility (this is not
  legal advice).
- **Which region.** The catalog's whole view by default, or `--region X Y W
  H`, a tile rectangle (`W` and `H` at least 1) that must lie inside the view
  bounds (`target.unknown` otherwise). A region of more than 4,096 tiles is
  refused (`output.budget`) before it is compared with the view.
- **Hidden layers.** `--hide-layers NAME[,NAME...]` leaves out render
  layers of the World profile, as the desktop's Layers row does
  ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#layers),
  [ADR 0021](../decisions/0021-sprite-display.md), E3): a hidden ground
  layer draws none of its terrain, any hidden render layer none of its
  placed objects, and everything else is drawn as without the option. It
  is read strictly: 1 to 64 distinct names separated by single commas, each
  1 to 128 bytes (a usage error otherwise, exit 2), and each a render layer
  of the profile, or the render is refused (`target.unknown`, exit 4, with
  the name's place in the list, never the name). The image is framed as
  below to the region and what is still drawn, so hiding art that reached
  past its tile can make it smaller; with every layer hidden it is the
  region's tiles in the clear colour. The report lists the hidden layers
  in `image.hidden_layers`. Nothing is written to the world, and `lint` is
  unaffected.
- **Rotation.** `--rotation DEGREES`, 0, 90, 180 or 270 (a usage error,
  exit 2, otherwise), turns the view clockwise as the desktop's View row
  does ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#facings-and-view-rotation),
  [ADR 0022](../decisions/0022-facings.md)): the plane turns about the
  vertical, so the region is seen from another side, and objects whose
  catalog `facing` turns with the view draw the art of their facing as
  seen from there. Only an isometric view turns: a turn of a top-down view
  is refused (`target.unknown`, exit 4). The region stays in plane tiles,
  and the image is framed as below to what the turned region draws. The
  report gives `image.rotation`; 0, the default, is the render as before.
- **Clock.** `--clock MILLIS`, decimal digits from 0 to
  9,007,199,254,740,991 (2^53 − 1; a usage error, exit 2, otherwise), is
  the view clock that chooses each catalog animation's frame, as the
  desktop shows it at that clock
  ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#animation),
  [ADR 0023](../decisions/0023-animation.md)). The image is framed as
  below to what the view draws then. The report gives `image.clock`; 0,
  the default, is the render as before, so an image is reproducible. A
  world without animation draws the same image at every clock.
- **How it is framed.** The camera is the desktop's default view camera
  narrowed to the region: centred on it, each art pixel `--scale` screen
  pixels (an integer from 1 to 8, default 1). The image is that camera's
  viewport, centred on the region and sized to hold everything the region
  draws (its ground, and objects that reach past their tile), so nothing the
  region draws is cut. Both sides are even, at least 2. The whole view's
  image is therefore exactly the middle of the CPU reference rendering of
  the scene the desktop prepares for its default 1280 × 800 view (tested,
  top-down and isometric); the desktop itself draws that scene on the GPU,
  which this does not compare with. Because the frame is centred, art that
  reaches far to one side leaves an empty margin on the other.
- **Regions and the whole view.** A region draws only the objects and ground
  of its own tiles. Its image equals that part of the whole view's image
  only when no art of the region's tiles reaches past the region and no art
  of other tiles reaches into it. In the neutral sample, a marker's art
  reaches 8 pixels above its tile: a region holding the marker's tile and
  the tile above is that part of the view, while one with the marker's tile
  on its top row is framed 8 pixels taller above and, centred, below (both
  tested). Terrain of a tile outside the region is never drawn into it; a
  placed object outside it is, whole, when its art reaches into the region
  ([ADR 0021](../decisions/0021-sprite-display.md)), and frames the image
  like the region's own art. When only such art makes the image too large,
  the `output.budget` message adds how many objects it is and the first two
  of their head tiles.
- **Bounds.** The image is at most 8,192 pixels a side and 16,777,216 pixels
  in all, the reference renderer's own target limits, the project-art
  mark's rows and columns included; past them `render` is refused (`output.budget`). The region is first compiled in an 8,194 ×
  8,194 viewport, the largest image and a pixel more on every side, to find
  what it draws; if any object or tile of the region has no art in that
  viewport, it is refused the same way. A region the desktop's default view
  can prepare but that, at this scale, exceeds the renderer's scene budget
  (its quads or the raster work they take) is refused `output.budget` too;
  `preview.unprepared` means the desktop's default view cannot be prepared
  either, and lint says why. The PNG may be at most 68,165,632 bytes, a
  backstop checked after encoding: storing an image of the most pixels
  uncompressed would take about 67.1 MB.
- **Determinism.** The same world and arguments give the same pixels on
  every platform CI tests, Linux and Windows (the goldens, digests of the
  decoded pixels, are checked on both); other platforms are expected to
  match but are not tested. The same build gives the same PNG bytes: the
  encoder is pure Rust with fixed settings (8-bit RGBA, balanced
  compression, adaptive filtering) and writes only the IHDR, IDAT and IEND
  chunks (tested: the header and the chunk list, not the compression). A
  different version of the encoder may compress differently.

### What it writes

`render` writes one new file, the one `--out FILE` names, and refuses any
output path it can see is inside the world; the cases it cannot see are
listed below. It creates no directory, and it never removes or replaces
anything that was at the name. On a refusal it leaves no file of its own;
after a failed write it leaves none either, except as the item on a failure
to write says.

- `FILE`'s directory must exist and be a directory that can be searched
  (`output.directory`).
- `FILE`'s last component must be a name every platform makes as written
  (`output.name`), by one rule on every platform: UTF-8, at most 255 bytes,
  without control characters (U+0000 to U+001F and DEL) or any of
  `\ : < > " | ? *`, not `.` or `..`, not ending in a dot or a space, not a
  Windows device name (CON, PRN, AUX, NUL, COM0 to COM9, LPT0 to LPT9, also
  with superscript digits, in any case, whatever follows a dot), and with no
  separator after it. The directories before it need not be UTF-8 and may
  hold any characters their platform allows; stderr escapes them.
- `FILE` must be outside the world root (`output.inside-world`). Its
  directory, with every link resolved, may be neither the root, with every
  link resolved, nor beneath it, so a link to the world, or to a directory
  in it, is inside. The two are also compared with each path component
  case-folded (lowercased, uppercased, then lowercased again, so that long
  s, sharp s, final sigma, ligatures such as `ﬁ` and the dotless i fold as
  file systems fold them): Linux keeps the case a path was typed in when it
  resolves it, even on a file system that ignores case (a network share, FAT
  or exFAT media, a casefolded directory), where `/share/WORLD` is the world
  `/share/World`. The fold fails closed for case and approximates the file
  system's folding: on a file system that tells case apart, a different
  directory whose path differs from the world's only in case, such as a
  sibling `WORLD` of `world`, is refused too.
- Not detected: aliases that neither comparison sees. A bind mount of the
  world elsewhere; the same name in another Unicode normalisation (NFC
  against NFD, which casefolding file systems treat as one); and Windows
  short (8.3) names such as `WORLDD~1`, on Windows or on a share served from
  it.
- Nothing may be at `FILE`'s name: no file, directory or link, not even a
  dangling link (`output.exists`). A link at the name is never followed. On a
  file system that ignores case, an entry whose name differs only in case
  counts.
- The image is drawn and encoded in memory before the file is made. The file
  is made through World's confined file access (`tilewright_source`), as the
  scripted demo writes its evidence; the editor's crates may not open files
  with the standard library. It is made with World's create-only write
  (`SourceDirectory::create`): an exclusive create (`O_CREAT | O_EXCL` on
  Unix, `CREATE_NEW` on Windows) that fails if anything is at the name, a
  link or a dangling link included, follows no link, writes all of the PNG
  and syncs the file. Nothing that was at the name before the write is
  removed, replaced or written through, on success or on any error. The
  name is checked before anything is drawn, through the directory that was
  checked (on Unix one directory handle, opened after the path was resolved
  and compared; on Windows the resolved path, reopened); something another
  process puts at the name after that check is refused by the create itself,
  as `output.exists` (exit 4), and left as it is.
- A failure to write (exit 5, `output.write`) prints the path as given,
  escaped, and the system's reason on stderr. If the write fails after
  making its file (a full disk, say): on Unix World removes the file only
  while the entry at the name is still that file (same device and inode,
  read without following a link); between that check and the removal, a
  window of the order of a microsecond, a file another process renames over
  the name would be removed instead, and POSIX offers no way to close it.
  World also keeps the file when it cannot confirm the entry is its file
  and remove it (the check or the removal fails). On Windows the file is
  never removed, so a partly written file may be left at the name. Whenever
  World did not remove its file, the refusal's message and stderr say that
  the file this command made may be left there, partly written, and stderr
  gives the failure's kind rather than World's text; removing the file is up
  to you.
- Not detected either: a directory swapped in for the resolved path before
  it is opened, or, on Windows, where every step goes by path, at any time;
  and on Unix, a process that can change an ancestor of the output
  directory can move or replace it, and the file is then made where the
  opened directory now is. In both cases the create still never replaces an
  entry.

The order is: the arguments (exit 2), the world loads (exit 3: its root must
resolve before the output is compared with it), the output path (the
`output.*` refusals), then the view and the drawing (`catalog.*`,
`target.unknown`, `preview.unprepared`, `output.budget`, `render.failed`).
A bad output path is therefore refused before anything is drawn, even for a
world whose view cannot be drawn. The world tree, the files beside it and
the output directory are left exactly as they were on every refusal (for
`output.write`, unless its message says its file may be left) and apart from
the one new file on success, which the tests check for each refusal code
except `render.failed`, which no test world can trigger.

## stack

`stack --pixel X Y` lists everything drawn at one pixel of the image
`render` draws with the same options, front to back: what a click there in
the desktop's Select mode lists and steps through
([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#picking-within-a-stack),
[ADR 0024](../decisions/0024-stack-picking.md)). It draws no image and
writes nothing.

- **The pixel.** Two decimal integers from 0 (a usage error, exit 2,
  otherwise), right and down from the image's top left corner. `--region`,
  `--scale`, `--hide-layers`, `--rotation` and `--clock` mean what they
  mean for [`render`](#render), and the view is framed by the same code, so
  a pixel of an image `render` wrote is asked about by repeating its
  options. A pixel outside the drawn view, one of the project-art mark's
  rows or columns included, is refused (`target.unknown`, exit 4), and so
  is a view `render` would refuse, with the same code.
- **What is listed.** Placed objects whose art covers the pixel, from
  whatever tile it reaches there, and ground cells. A pixel where an
  object's art is transparent is not on that object. The first entry is
  what a click there selects in the desktop editor. Objects and terrain of
  hidden layers are not listed. An empty list means the clear colour.
- **Order.** The scene's own draw order, front first. Among objects of one
  tile, `render_layer` decides it, then `sub_layer`; with both equal, the
  one later in the chunk's object list is in front. `z` takes no part: it
  lifts the art on the screen and never brings it forward. The entries give
  all three.

## Limits

Every list is bounded; a bounded list `name` is followed by `name_more`, the
number of items it left out. Free text longer than its bound is cut and
followed by `name_clipped: true`. The numbers live in
`crates/tilewright-editor-observe/src/limits.rs`:

| Bound | Value |
|---|---|
| Characters of one free-text value | 256 |
| Bytes of one printed report | 1,048,576 (1 MiB) |
| `overview`: planes | 64 |
| `overview`: spatial layers per plane | 16 |
| `overview`: render layers, terrains, view zones, entries of each grant list | 64 each |
| Field names, default names and granted fields per object or prototype; fields per object | 8 |
| `catalog`: variants, mixes and mapped variants per prototype | 16 each |
| `tile`: objects | 16 |
| `tile`: anchors on the tile; arrivals | 8 each |
| `catalog`: prototypes, terrain choices | 128 each |
| `catalog`: zones | 64 |
| `catalog`: `--match` | 64 bytes |
| `lint`: findings listed (all are counted) | 256 |
| Load failure: diagnostics listed (`problems` counts all, at most 256) | 128 |
| `render`: tiles in the region | 4,096 |
| `render`: image side; image pixels | 8,192; 16,777,216 |
| `render`: `--scale` | 1 to 8 |
| `render`: PNG bytes | 68,165,632 |
| `render`: diagnostics listed | 16 |
| `render`: `--hide-layers` names; bytes of one name | 64; 128 |
| `stack`: entries; region, image, `--scale` and `--hide-layers` | 64; as `render` |

Beyond loading the world, each command does work proportional to the world's
size at most. The bounds are computed so that every report fits the output
budget at its worst: every list full, every id at World's longest and every
free-text value made of characters that print as 12-byte escapes. Tests
build a near-worst case and check it fits; the largest JSON reports there
are a load failure (about 827 KB), `overview` (about 448 KB) and `tile`
(about 437 KB). A report past the budget would be refused
(`output.budget`) rather than cut. The CLI does not page: `--match` narrows
`catalog`, and `tile` takes one tile at a time. The MCP server pages every
list cut here ([docs/MCP.md](MCP.md#paging)).

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success. For `lint`: no finding is an error. |
| 1 | `lint` only: at least one finding is an error. |
| 2 | Usage error: nothing is printed on stdout and the usage goes to stderr. |
| 3 | The world does not load: the load failure is the output. |
| 4 | Refused, with a stable code: `target.unknown` (the tile's plane does not exist, the region or `stack`'s pixel is not inside the view, `--hide-layers` names a layer that is not a render layer of the profile, or `--rotation` turns a top-down view), `output.budget` (a report, region, image or scene past its bound), for `render` and `stack` `catalog.absent`, `catalog.invalid`, `preview.unprepared` (no view to draw; lint says why) and `render.failed` (the reference renderer failed), and for `render` `output.directory`, `output.name`, `output.inside-world` or `output.exists`. |
| 5 | `render` only: the image could not be written (`output.write`); nothing that was at the name is touched, and this command leaves no file of its own unless the message says its partly written file may be left (on Windows, or on Unix where World could not confirm the entry is its file and remove it; see [What it writes](#what-it-writes)). A name taken between the check and the write is `output.exists` (exit 4) instead. |

`lint` follows the world CLI's `diff` convention (0 clean, 1 findings, 2
usage) and adds 3 for a world that does not load, which every command shares.
