# ADR 0021: sprite display in the preview

Status: accepted, 2026-12-12 (sprite display, editor pull request E1 of 2);
amended 2026-12-13 by E2 and by E3.

A world imported from a project with a large sprite library should show
its art faithfully in the preview, in isometric views especially. Before
this pull request a library of that size did not load, and one prototype
in view without art stopped the whole view. This ADR records the first
set of sprite display features. Each is an editor catalog member or
preview behaviour; none changes the World format.

## Owner decisions, 2026-12-12

1. **One ADR for the first set**, this one, covering four features: large
   libraries load with placeholder art for prototypes the catalog does
   not map (this pull request), then each prototype's pivot, scale and
   footprint (E2, below), and in the renderer a ground-first isometric
   pass (renderer 0.9.0, below). All are editor catalog members or
   renderer behaviour; the World format does not change.
2. **Tall art in isometric views is solved in the renderer** by drawing
   ground first, not by a per-prototype flag that draws art twice.
3. **Large libraries: on-demand art** (after the measurement below). The
   catalog lists every entry, but only the art views and palette rows
   use is loaded, under the 64 MiB budget, least
   recently used first out. The listing stays bounded, at measured values
   that fit about 10,000 sprites with room to spare.
4. **Broken art is found when first shown**, and drawn with placeholder
   art with a warning finding; it never refuses the whole view.
5. **The editor's World load budget** grows to a measured value in this
   pull request, with no format change.
6. **Later, each with its own design first:** animation, picking within a
   stack and editing its draw order, facings with view rotation, and
   lighting or tint.

## Placeholder art (this pull request)

- **An unmapped prototype draws a placeholder.** A terrain tile or placed
  object in the view whose prototype the catalog does not map is drawn
  with art the preview generates, instead of refusing the view. There is
  one image per anchor: `ground` art is the tile's own shape (a diamond in
  isometric, the square top-down), a 4 × 4 grey checker along the tile's
  axes with a dark rim; `standing` art is an upright card half a tile wide
  and one tile tall, a 2 × 4 checker with a one-pixel rim. Terrain gets
  the ground placeholder, placed objects the standing one. The art is
  generated in `crates/tilewright-editor-preview/src/placeholder.rs`, MIT,
  nobody's art, and neutral grey, so it reads as "art missing" in both
  projections and against any palette. Each prepared view serves it under
  the two resource identities after the catalog's own (`count + 1` for
  ground, `count + 2` for standing art; `placeholder_resources`), not
  reserved ones at the top of the range: the desktop composes its
  interface's textures above the highest identity a frame draws, and the
  top is the cell reference art's (review fix, 2026-12-12).
- **It is ordinary art to everything else.** The shared renderer
  projects, sorts, draws and picks it, so selecting, moving, field edits
  and deletion work on a placeholder object as on any other. Grants that
  name prototypes (`editing.objects`, terrain values, stamps, road
  styles) still need a mapped prototype, as before: placing a prototype
  with no art is not offered.
- **One bounded finding.** A view with placeholder art gives one
  `preview.placeholder-art` diagnostic: the objects and terrain tiles
  drawn with it, the number of distinct prototypes, and the first 8 in
  byte order, then "and N more". World identifiers are at most 128 bytes,
  so the message is at most about a kilobyte. The desktop prints it with
  its other diagnostics; CLI and MCP `render` list it in `diagnostics`;
  `lint` reports it as a **warning** for the desktop's default view, since
  the view opens but the catalog is probably missing entries.
- **A catalog with no prototypes stays valid.** It never was an error at
  load; only its views failed as soon as anything was drawn. Now such a
  catalog draws every prototype with placeholder art. It is a reasonable
  first step for an importer that writes the catalog before the art, and
  refusing it now would break catalogs that load today.
- **What still refuses a view:** a mapped terrain prototype whose art is
  not anchored `ground`, an object with no render layer, an object
  without a uid, and every budget. Those are mistakes in the catalog or
  the world, not missing art.
- **Preparing a view no longer copies the catalog's art.** Each prepared
  preview used to copy every loaded resource's bytes into its own
  provider. It now serves its own art (the cell reference art and any
  placeholder) and shares the loaded catalog's. Preparing the benchmark's
  view below took 4.1 ms with a 1,024-prototype library, 13 ms with
  4,096 and 26 ms with 8,192 before; 1.8-1.9 ms at every size after.

## Library size: the measurement before the choice

`crates/tilewright-editor-testkit` has a generator,
`sprite_library(count, placed)`: the neutral sample plus `count`
prototypes `lib_00000`, ..., each with its own generated MIT ATX1 sprite
and definition file, cycling through 64 × 32 ground art and standing art
of 64 × 64, 64 × 96, 96 × 128, 128 × 128 and 128 × 256 pixels (about
39 KiB a sprite), and one 32 × 32 chunk floored with the sample's grass
holding `placed` objects of the library's standing prototypes
(`sprite_library_scaled` divides every side, for tests). The benchmark
`crates/tilewright-editor-preview/tests/sprite_library.rs::sprite_library_benchmark`
(ignored by default) first measured the loader as it was, which read
every resource at load, under limits wide enough for any size; it now
measures the design below under the default limits:

```sh
TMPDIR=/path/on/a/disk TILEWRIGHT_BENCH_LIBRARY=4096 cargo test --release \
  -p tilewright-editor-preview --test sprite_library -- --ignored --nocapture
```

2026-12-12, release build, renderer 0.8.0, Linux 7.0, AMD Ryzen 9
9950X3D, 64 GB, world on ext4 (NVMe RAID), warm cache, each size run
alone, 1,024 placed objects (768 distinct sprites in the view at 1,024 prototypes, 1,024 at the larger sizes),
with the eager loader and the sharing fix above:

| Prototypes | Art | Catalog text | World open | Catalog parse | Catalog load | Prepare view | Revalidate | Resident after load | Peak |
|---|---|---|---|---|---|---|---|---|---|
| 1,024 | 39 MB | 468 KB | 7-8 ms | 1.7 ms | 45-49 ms | 1.9 ms | 22-24 ms | +39 MB | 71 MB |
| 4,096 | 156 MB | 1.8 MB | 24-27 ms | 6.4-6.7 ms | 189-205 ms | 1.8 ms | 89-94 ms | +130 MB | 239 MB |
| 8,192 | 312 MB | 3.6 MB | 47-54 ms | 13-14 ms | 350-381 ms | 1.9 ms | 178-198 ms | +361 MB | 573 MB |

Ranges cover two to four runs. "Catalog parse" is the catalog text's
JSONC parse alone, what a load that reads no resource file would still
do; "catalog load" is `loader::load`, which also reads, hashes and checks
every resource; "revalidate" is `loader::revalidate`, which the desktop
and the session run before every click, placement, publication and
rebuild of the view, and which reads and hashes every resource file
again. 16,384 prototypes, one definition file each, passed the app's
World load budget of 16,384 files ([below](#the-world-load-budget)).

What the numbers said: load time, memory and revalidation all grew with
the library's bytes, about 1.2 ms, 1 MB and 0.6 ms per MB of art, while
preparing a view did not. The limits then (1,024 resources and
prototypes, 64 MiB of art, a 1 MiB catalog) refused every row past the
first. At 4,096 prototypes the one-time load was short, but every click
paid about 90 ms to recheck art the view did not draw. The owner chose
between raising the caps with everything loaded, and reading art on
demand under the budget; she chose the second.

## Library size: the design

- **The listing.** `loader::load` parses and checks every catalog entry
  (path, license, digest, declared size), as before, and refuses a
  resource whose declared size passes the 16 MiB file limit from its entry
  alone. The listing bounds rise from 1,024 entries, 65,536 values and
  1 MiB to **16,384 entries per list, 262,144 JSON values and 8 MiB**. A
  generated library of 16,384 resources and prototypes, pretty-printed, is
  about 7.3 MB and 213,000 values; 10,000 sprites are 4.5 MB. The JSONC
  line bounds now follow the byte bound, so a compact one-line catalog
  loads like a pretty one (the toolkit's default refused a line over
  1 MiB). Past any bound the load is refused with a message that names
  the bounds.
- **The art.** A catalog whose declared art fits the budget for loaded art
  (`maximum_total_resource_bytes`, 64 MiB) is read whole at load, as
  before, so small catalogs behave exactly as they did. A larger one reads
  nothing at load. `loader::prepare_view`, which the desktop, CLI and MCP
  now use instead of `prepare`, prepares the view, loads (reads, hashes
  and checks) the art it draws, reserves that art until the next view,
  and prepares again if any was missing. The public `prepare` refuses a
  view whose art is not loaded, naming the first file. The desktop loads
  the art of the thumbnails a frame can show (the prototype being placed
  and the palette rows from the scroll position on) in one
  `loader::ensure_prototypes` call per frame, in the room the view's art
  leaves: rows only ever unload other rows' art, least recently used
  first, and a row that does not fit shows no thumbnail. A view whose art
  alone passes the budget is refused with both sizes; that needs over
  64 MiB of distinct art in one view of at most 4,096 cells.
- **Whatever a frame draws, it holds by `Arc`** (review fix): a prepared
  view holds the catalog art it draws and its ghosts' art, and a frame
  holds its thumbnails (`loader::with_art`), so unloading never takes art
  from a frame, and nothing reads art while drawing. A prepared view holds
  only the art it draws, so the loaded art and what views and frames hold
  stay near the budget: at most the budget, plus a view's art that a
  newer view unloaded while the older one is still on screen, plus the
  thumbnails of one frame, plus the art of the latest terrain edit plan's
  ghosts on the view on screen (each `ghost_quads` call first lets the
  previous plan's go, and a refused plan holds none).
- **Revalidation** before every edit, pick and publication rereads the
  catalog text, the art loaded now (normally including the current
  view's; each must still match its entry), and the broken art (each must
  read as it did), not the whole library. If either changed on disk, the
  edit, pick or publication is refused with "preview resource changed:
  ...; reopen required", as before this pull request.
- **The trade-off of loading on demand** (review fix, 2026-12-13): art
  that changes on disk after it was unloaded is not checked until it is
  read again, and then, failing its checks, it is broken art like any
  other: drawn with placeholder art and reported, never a refusal. A
  first design remembered art that had matched once and refused its later
  change as a change on disk; it blocked editing whenever broken art was
  in view and kept spawning edge cases, so it was dropped.
- **Broken art** (missing, a link, unreadable, over the bytes its entry
  gives, not a valid ATX1 image, the wrong size or the wrong SHA-256; each
  read is bounded by the entry's own size) is recorded when first read and
  drawn with placeholder art, with its entry's anchor. One
  `preview.broken-art` diagnostic per view gives the files, the objects
  and tiles drawn, and the first 8 paths with their reasons, in fixed
  words. Art that fails while a set loads never stops the rest loading. A
  broken file is not read again; a later change to it is a change on disk
  that revalidation reports, so the session reopens. A palette row
  with broken art shows no thumbnail; a row's height depends only on
  whether its prototype is mapped and not known to be broken, so the
  palette does not move as art loads.
- **Lint checks every art file** (coordinator's decision, 2026-12-12).
  Loading on demand is for the editor's views. CLI and MCP `lint` read
  and check every resource the catalog lists, one at a time, keeping none
  loaded, and report one `catalog.broken_art` warning with the count and
  the first 8 paths and reasons; it replaces the view's
  `preview.broken-art` in lint. So a lint run in CI catches bad art
  anywhere in the library, not only in the default view. It costs one
  read of the whole library per lint (about 380 MB at 10,000 sprites).
  The MCP snapshot folds the broken art (paths and the SHA-256 of what was
  read) into its binding, so `refresh` reports a change when art on disk
  changes.
- **Before this, a missing or mismatched art file refused the whole
  catalog at load.** Tests that relied on that now expect broken art, and
  two MCP tests use an oversized resource for an invalid catalog instead.

Measured as above, with `prepare_view` under the default limits, each
size run alone, two runs each. "First view" is the first `prepare_view`
after load, reading the view's art (1,024 distinct sprites, 49 MB, for
the larger libraries); "view" is a later one:

| Prototypes | Art | Catalog text | World open | Catalog load | First view | View | Revalidate | Loaded art |
|---|---|---|---|---|---|---|---|---|
| 1,024 | 39 MB | 468 KB | 7 ms | 43 ms (all read) | 2.3-2.5 ms | 1.9 ms | 21-22 ms | 39 MB |
| 4,096 | 156 MB | 1.8 MB | 24 ms | 11 ms | 53-54 ms | 1.9 ms | 26-27 ms | 49 MB |
| 10,000 | 381 MB | 4.5 MB | 52-60 ms | 30-40 ms | 54-61 ms | 2.0-2.8 ms | 28-33 ms | 49 MB |
| 16,000 | 610 MB | 7.1 MB | 91-93 ms | 50-53 ms | 56-59 ms | 2.2 ms | 29-30 ms | 49 MB |

Opening only an existing 10,000-sprite world (`TILEWRIGHT_BENCH_OPEN`),
the process's memory peaked at 80-85 MB (also after the review fixes). With the old eager loader the
same library would have needed about 480 ms to load, about 400 MB
resident and about 220 ms per revalidation (extrapolated from the 8,192
row above). Load, memory and per-click cost now follow the view.

## The World load budget

`tilewright_editor_document::prototype_load_options` is the editor's own
bound (World's defaults are far larger), so it changes here: from 16,384
files and 32,768 directory entries to **65,536 files and 131,072
entries**; 64 MiB of World source stays. A prototype is one definition
file, so a library at the catalog's bound needs 16,384 files beside the
world's chunks; the old budget refused the 16,384-sprite benchmark world
with `source.budget`. The 10,000-sprite world (20,061 files, 10,023
definitions) opens in 52-60 ms.

The provisioning helpers copy the whole world, art included, so their
bounds rise with it: from 65,536 entries and files and 160 MiB to
**131,072 and 1 GiB** (`tools/provision-prototype.py`, shared by the
sandbox): room for the World budget, 16,384 sprites at the measured
39 KiB average (about 640 MiB) and the 8 MiB catalog. Copying the
10,000-sprite world (20,061 files, 405 MB), every file synced, took 24 s,
which is what a desktop session or sandbox start of such a world costs.

## E2: pivot, scale and footprint

Status: accepted, 2026-12-13 (pull request E2 of 2). Built first on
renderer 0.8.0, then moved to 0.9.0 in the same pull request once
tilewright-ui 0.3.0, which moves the shared UI crates to renderer 0.9.0,
was released (below).

- **The members.** A catalog prototype entry may set `pivot`, `scale` and
  `footprint`, optional members in both formats, `/1` and `/2` (a choice
  made here: the design named `/2`): every format member is closed, so an
  older editor refuses them, as
  [ADR 0004](0004-project-art-in-the-preview.md) allows within a version,
  and the `editing` members before them were added the same way. They are
  read strictly, and a bad value refuses the catalog at load with a
  message naming the prototype:
  - `pivot: [x, y]`, the foot point in image pixels from the art's top left
    corner, each a finite number from -8,192 to 8,192 (the scene's largest
    texture side), fractions allowed. Left out: the bottom centre
    `[width / 2, height]`, as before.
  - `scale`, a number from 1/64 to 16 (the renderer's bound), the same
    along both axes. Left out: 1. The art's larger side times the scale
    must stay within the renderer's largest quad span, 8,191 pixels at
    zoom 1 (one below the scene's largest side), or every view that drew
    it would fail and CLI and MCP renders would refuse with
    `output.budget`; a larger product refuses the catalog at load. The
    check covers every standing entry, scaled or not (scale 1 by default),
    with the scale as the `f32` the renderer is given, so 8,191-pixel art
    loads and 8,192-pixel art is refused. Ground is checked too, unscaled:
    isometric flat ground is drawn at its art's own size, so its larger
    side must fit; top-down ground spans its footprint's tiles, so its
    larger footprint side times the tile size must. Lint
    warns with `catalog.oversized_art` for standing art past that span at
    the editor's largest zoom, 8 (review fix, 2026-12-13).
  - `footprint: [w, h]`, integers from 1 to 64, from the head tile, the
    minimum corner, as the renderer counts it. Left out: `[1, 1]`.
- **The pivot convention.** The renderer puts standing art's bottom
  centre on the foot (the front of the footprint), scales the art about
  that point and adds `offset_px` without scaling it. So a pivot
  `[px, py]` at scale `s` on art `w` × `h` becomes
  `offset_px = [(w / 2 - px) · s, (h - py) · s]`; the pivot then stays on
  the foot at every scale. The default pivot gives `[0, 0]`, so catalogs
  without the member draw as before. Placeholder art, for unmapped or
  broken art, keeps the neutral offset and scale; broken art keeps its
  entry's footprint.
- **Refusals.** The renderer refuses ground with an offset, a scale or a
  `z` rather than ignoring them, and isometric ground with any footprint
  but 1 × 1. So `pivot` and `scale` are refused on a `ground` entry, and
  a ground `footprint` other than `[1, 1]` in an isometric world, each at
  catalog load. Top-down ground may cover a footprint. Terrain draws one
  tile per cell whatever its entry's footprint; the footprint is for
  placed objects. The `catalog` report lists each member an entry sets;
  `lint` reports a refused catalog as its load error.
- **Culling by drawn extent.** A view draws each placed object whose
  footprint meets the view's tiles, or whose art's rectangle overlaps the
  area those tiles cover on screen at any height between their lowest and
  highest (a separating-axis test on the screen and lattice axes in
  isometric views, on open intervals). Art that only touches the view's
  edge is not drawn: the renderer fills only pixels whose centres lie
  inside a quad, so it would cover no pixel of the view (review fix,
  2026-12-13; a one-pixel pad tried first pulled every tile-sized
  top-down sprite on the ring into the view and the images `render` sizes
  to hold it). Isometric ground keeps a one-pixel pad, since bent ground,
  mapped onto a diamond enlarged by the renderer's seam bleed, reaches
  about a pixel past its flat rectangle. The art's rectangle follows the
  renderer's documented anchors, offset and scale, including the
  half-pixel lift of isometric standing art (the renderer lifts the foot
  `0.5 · zoom` screen pixels: the model is exact at even zooms and
  conservative to within a pixel at others, where the renderer snaps),
  raised by the object's own tile height and, for standing
  art, its `z`. When a CLI or MCP `render` would be too large only
  because such art from outside the region is drawn whole (the region's
  own tiles fit), the refusal says so, naming the objects by count and up
  to two distinct head tiles: numbers only, never world text, and at most
  the report's 256 characters with World's widest coordinates. This only selects what the renderer is given; it never places,
  orders or picks (`crates/tilewright-editor-preview/src/reach.rs`). Before
  this a view drew only the objects whose head tile lay in it, so tall art
  standing just below or right of an isometric view vanished.
- **The culling margin.** The chunk scan reaches beyond the view as far
  as the catalog's largest footprint and its tallest and widest standing
  art (each entry's rectangle after pivot and scale, and the placeholder
  card) can reach, plus the lift heights and `z` can give: twice the
  largest `|height|` and the largest object `|z|` of the view's plane and
  layer in the chunks within 256 tiles of the view (an object at one sign
  against view tiles at the other), in tiles of lift. That lift is read
  for a World revision, plane, layer and that chunk window and kept with
  the loaded art, so a height spike far away never widens a view's scan
  and no whole-layer scan runs. Each side is at least as far as the
  height field reaches and at most 256 tiles, so the scan stays bounded;
  art reaching further than that is drawn only from heads inside it. The object
  budget now counts the objects drawn, not every object in the chunks
  scanned. Three library tests that assumed a one-tile view draws only its
  own tile in a full chunk place fewer objects instead.
- **Heights outside the height field.** The renderer counts a tile outside
  the view's height field (the view and one tile around it; top-down also
  as far left and up as the catalog's largest ground footprint, less one
  tile, so ground covering the view's first tiles has its head in the
  field and does not pop out while panning) as height 0,
  and bends ground against the field's neighbours. A standing object drawn
  from beyond it therefore gets its layer base and tile height added to
  its `z`, which the renderer treats alike. **Ground objects are drawn only
  when their head tile is in the field** (review fix, 2026-12-13): beyond
  it the renderer drew isometric ground as a mesh hundreds of pixels tall
  against the ring's heights, or at height 0, too low. Only standing art
  reaches in from beyond the field.
- **The note.** `preview.effects-neutral` says "neutral effects and
  one-tile footprints" only while no entry sets a `footprint`; otherwise
  "neutral effects".
- **Ground with a `z`** (owner addition, 2026-12-12; coordinator's choice,
  2026-12-13). Renderer 0.8.0 and 0.9.0 both refuse a lift on ground, so a
  placed object anchored `ground` with a nonzero `z` failed the whole
  view. It now draws on its tile with `z` ignored, and the view gives one
  `preview.ground-z-ignored` diagnostic with the count, a warning in
  `lint`. Standing art keeps its `z`.
- **Ground at its own size** (owner addition; coordinator's choice
  (a), 2026-12-13). No catalog member. The renderer already draws flat
  isometric ground at the art's own pixel size, centred on the diamond
  with its bottom `(tile_height - 1) / 2` below the centre, so 48 × 23 art
  on a 48 × 24 tile draws 48 × 23; bent ground is fitted to the tile's
  corners, and top-down ground is stretched to its tile or footprint. A
  test pins the 48 × 23 case. Anchoring ground by a pivot would need a
  renderer change, since ground refuses an offset.
- **Render-layer order** (owner addition, low; review fix, 2026-12-13).
  The preview refused any profile whose ground layers were not its first
  render layers, while the World FORMAT example puts a `sys` layer first.
  It now accepts any order, with the drawing of before: the renderer is
  given remapped ranks, the ground layers first and then the other render
  layers, each in the profile's render-layer order, with the ground rank
  count the number of ground layers. A profile whose ground layers come
  first keeps its ranks. A first version gave the profile's own ranks and
  counted up to the last ground layer, which put a standing `sys` object
  in the top-down ground pass, under its floor and unpickable, and broke
  depth for a layer between two ground layers.
- **The editing tools keep reasoning by head tile.** Move, erase, remove,
  stamps, the edit area and the per-prototype grants all use an object's
  `at`. An object drawn from outside the view is picked and selected as
  any other, but per-prototype grants treat it as outside the view.
  Footprint-aware tools are a later owner choice.

## E3: show and hide render layers

Status: accepted, 2026-12-13 (an addition after the first set). In a sample
of imported maps, about 23% carry objects on render layers that only editors
show, such as system markers, and the preview draws them over the art. E3
lets a person hide any render layer of the World profile in the view.

- **View state only.** The hidden layers are a set of render-layer names
  on the preview's view (`ViewSpec::hidden_layers`), never a catalog or
  World member: nothing is written, every session starts with every layer
  shown, and the World format does not change. Each name must be a render
  layer of the profile, or preparing the view is refused.
- **What the preview leaves out.** A hidden ground layer emits none of its
  terrain cells, and any hidden render layer none of its placed objects,
  so neither is drawn, ordered or picked. Nothing else changes: the
  height field, the reach and culling rules, the scan margin, the bounds
  and the ranks are worked out as with every layer shown, so the other
  layers draw exactly as before. The default, the empty set, gives the
  same scene and frame as before E3 (tested; no golden changed). The cell
  reference scene, which the tools aim at, is not art and is unchanged.
- **Desktop.** The Layers row sits with the other view toggles, right
  after the height toggle, in every mode, and says "Layers: all shown" or
  "Layers: 1 of 3 hidden"; it lists or folds one row per render layer,
  "item: shown" or "item: hidden", which hides or shows it. No key: every
  free letter is taken. A first version put the row last in the sidebar,
  where the Place palette filter's pull-back scrolled it into the matches'
  place; with the toggles it is always where they are. It is always laid
  out, so in a small window a filtered palette can leave one match below
  the fold, one scroll away. A toggle draws the
  view again as a resize does, so an open draft or portal step stays. A
  click says what it did on the status line, and while any layer is hidden
  the details name them in the profile's order. Hiding the layer of the
  selected object, or the ground layer of the selected cell, clears the
  selection. Portal badges leave out objects of hidden layers.
- **What is shown is what is edited.** Placing, stamping or copying onto a
  hidden render layer (by the grant's layer of each prototype), and
  painting, filling, scattering or drawing a road on a hidden ground layer,
  are refused before anything is prepared, naming the layer to show; the
  status line says so before any click or stroke in Place and Terrain
  mode. Showing the layer by itself would change the view without being
  asked. An area erase and a copy leave the objects of hidden layers out
  and count them. The erase names them in the action itself, the optional
  `skip_layers` of `remove_objects` (ADR 0018, Determinism), which the
  desktop fills from the hidden layers for its preview and its release
  alike; view state is never an engine input, so a recorded step removes
  the same objects wherever it is dispatched again (delta review fix,
  2026-12-13). Every change is
  checked drawable with every layer shown, so hiding layers never lets an
  undrawable change be saved (review fix, 2026-12-13). Undo and Redo are
  never refused and may change a hidden layer; the status line then says
  so. Heights, zones and anchors write no render layer.
- **CLI and MCP.** `render --hide-layers NAME[,NAME...]` and the MCP
  `render` tool's `hidden_layers` take the same set, read strictly (1 to
  64 distinct names, each 1 to 128 bytes or characters, and each a render
  layer of the profile: `target.unknown` otherwise, naming the place in
  the list, never the name). The image is framed to the region and what is
  still drawn, and the report's `image.hidden_layers` lists the hidden
  layers in the profile's order, only when some are given, so other
  reports are byte-identical. `lint` is unaffected.
- **Not here.** Locking layers, picking within a stack or cycling through
  it, draw-order editing, animation and facings.

## Isometric order (renderer 0.9.0)

The editor pins renderer 0.9.0 (every `tilewright-render-*` crate and
`tilewright-scene` at `=0.9.0`) and tilewright-ui 0.3.0 (`tilewright-ui`
and `tilewright-ui-render` at `=0.3.0`), which pins the same renderer, in
the E2 pull request. The shared text field hands the editor's renderer
text system and scene to `tilewright-ui-render`, so both had to move
together. The renderer draws flat or lower ground in a first pass, so
standing art wider or taller than its tile is never cut by ground it
stands on or in front of; ground raised above the base of art in front of
it still hides what is behind it. Picking and semantic masks follow the
drawn order. The editor gains it by pinning the release, with no catalog
change. 0.9.0 keeps the ground rules above (no offset, scale or `z` on
ground; isometric ground one tile) and the flat isometric ground anchor,
and its UI font assets are byte-identical to 0.8.0's.

No committed frame or golden changed with the pin: every golden (the
`render` PNG digests and the CLI and MCP reports) is of the top-down
neutral sample or meadow worlds, and the order change is isometric only.
The isometric desktop tests still pass unchanged. A new preview test
(`isometric_standing_art_is_not_cut_by_flat_ground_in_front_of_it`) pins
the change: 64 × 32 standing art on a 32 × 16 tile keeps every pixel of
its rectangle on 0.9.0, while on 0.8.0 the ground of the next diagonal
painted over its lower corners.

## Not decided here

Picking within a stack and draw order editing, lighting and tint, an
image decoder, and a palette grid browser. Facings and view rotation are
[ADR 0022](0022-facings.md); animation is [ADR 0023](0023-animation.md).
