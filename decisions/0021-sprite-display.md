# ADR 0021: sprite display in the preview

Status: proposed, 2026-12-12 (sprite display, editor pull request E1 of 2).
The library-size design is waiting for the owner's choice; see
[below](#library-size-waiting-for-the-owner).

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
3. **Later, each with its own design first:** animation, picking within a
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
  two reserved resource identities just below the cell reference art's,
  above every catalog resource.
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

## Library size: the measurement

`crates/tilewright-editor-testkit` has a generator,
`sprite_library(count, placed)`: the neutral sample plus `count`
prototypes `lib_00000`, ..., each with its own generated MIT ATX1 sprite
and definition file, cycling through 64 × 32 ground art and standing art
of 64 × 64, 64 × 96, 96 × 128, 128 × 128 and 128 × 256 pixels (about
39 KiB a sprite), and one 32 × 32 chunk floored with the sample's grass
holding `placed` objects of the library's standing prototypes. The
benchmark
`crates/tilewright-editor-preview/tests/sprite_library.rs::sprite_library_benchmark`
(ignored by default) loads it under limits wide enough for any size, so
it measures the current loader's work rather than its refusals:

```sh
TMPDIR=/path/on/a/disk TILEWRIGHT_BENCH_LIBRARY=4096 cargo test --release \
  -p tilewright-editor-preview --test sprite_library -- --ignored --nocapture
```

2026-12-12, release build, renderer 0.8.0, Linux 7.0, AMD Ryzen 9
9950X3D, 64 GB, world on ext4 (NVMe RAID), warm cache, each size run
alone, 1,024 placed objects (768 distinct sprites in the view at 1,024 prototypes, 1,024 at the larger sizes),
after the sharing fix above:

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
again. 16,384 prototypes, one definition file each, pass the app's World
load budget of 16,384 files, so a library of that size needs definitions
grouped into fewer files whatever the preview does.

What the numbers say: load time, memory and revalidation all grow with
the library's bytes, about 1.2 ms, 1 MB and 0.6 ms per MB of art, while
preparing a view does not. The current limits (1,024 resources and
prototypes, 64 MiB of art, a 1 MiB catalog) refuse every row past the
first. At 4,096 prototypes the one-time load is short, but every click
pays about 90 ms to recheck art the view does not draw.

## Library size: waiting for the owner

Two designs fit the measurement. Neither changes the catalog format.

- **A. Raise the caps, keep everything resident.** Entries to 8,192 (and
  `maximum_catalog_values` to match), the catalog to 4 MiB, art to
  512 MiB, from the table above; load stays as it is. To keep clicks
  smooth, `revalidate` checks the catalog text and only the resources the
  current prepared view draws (what a pick can depend on), not every
  loaded file. Cost: load time and memory still grow with the library
  (380 ms and about 360 MB at 8,192), and the next size step needs the
  caps raised again.
- **B. List everything, hold only what the view uses.** The catalog
  still lists and checks every entry (raise entries and catalog bytes as
  in A), but a resource is read, hashed and checked when a view first
  needs it and stays resident under the existing 64 MiB budget, least
  recently used first; `revalidate` checks the resident files. Load, memory
  and per-click cost then depend on the view, not the library (catalog
  parse about 7 ms at 4,096). Cost: a larger change (a resource step
  before each `prepare`, and palette thumbnails loaded as they are shown),
  and a broken or missing art file is found when it is first shown, not
  at open, so the owner also chooses whether that refuses the view or
  draws a placeholder with a finding.

## E2: pivot, scale and footprint (next pull request)

To be filled by E2. Optional catalog prototype members within
`tilewright.editor-preview/2` (format members stay closed, so an older
editor refuses them, as [ADR 0004](0004-project-art-in-the-preview.md)
allows): a pivot, the foot point in image pixels (default: today's
bottom centre); a positive scale; and a footprint of 1 to 64 tiles a
side, with the head at the minimum corner. Prepare passes them to the
renderer's existing `offset_px`, `scale` and `footprint`; culling uses the
drawn extent rather than the head tile. The editing tools keep reasoning
by head tile.

## Isometric order (renderer 0.9.0)

To be filled when the editor adopts renderer 0.9.0. The renderer draws
flat or lower ground in a first pass, so standing art wider or taller
than its tile is never cut by ground it stands on or in front of; ground
raised above the base of art in front of it still hides what is behind
it. Picking and semantic masks follow the drawn order. The editor gains
it by pinning the release, with no catalog change.

## Not decided here

Animation, facings and view rotation, picking within a stack and draw
order editing, lighting and tint, an image decoder, and a palette grid
browser.
