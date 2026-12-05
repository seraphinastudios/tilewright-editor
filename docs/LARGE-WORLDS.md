# Large worlds

How the editor's world path scales with world size, how to measure it, and
why the native app's load budget is what it is.

## The generator

`tilewright_editor_testkit::large_world_chunks(side, objects_per_chunk)` grows
a copy of the neutral sample (`fixture_world("prototype-neutral")`) to
`side` × `side` chunks of plane `main`, layer 0: 32 × 32 floor tiles of the
sample's `grass` and `sand` in a fixed pattern, and up to 1,024 of the
sample's standing objects (`stone`, `bush`, `crate`, `lamp`) per chunk on
distinct tiles. The sample's own chunks stay. `large_world_catalog` sets the
catalog's view. Both are pure and deterministic: the caller copies the
sample and writes the files, and a test pins the SHA-256 of a small world's
files, so a change to the generator is deliberate. The art is the sample's
MIT art; nothing else enters the world.

## The benchmark

`crates/tilewright-editor-preview/tests/large_worlds.rs` holds checks that
run with the workspace's tests (the app's budget opens and shows a
16 × 16-chunk world, past the old 256-file cap; the edit path gives what
full loads give) and two benchmarks that are ignored by default: this one,
and the reuse check [below](#incremental-reload). Run the benchmark in
release:

```sh
TMPDIR=/path/on/a/disk cargo test --release -p tilewright-editor-preview \
  --test large_worlds -- --ignored --nocapture large_world_benchmark
```

For each size it generates a world in a temporary directory under `TMPDIR`
(set it to a directory on the disk you want to measure, not a tmpfs) and
prints the world's files and source bytes, then:

| Field | What is timed |
|---|---|
| `open_ms` | `WorldDocument::open_prototype`, the app's open (median of 3) |
| `edit_preview_ms` | `tilewright_editor_commands::preview` of a one-tile paint: plan plus baseline reload (median of 3) |
| `commit_ms` | `History::commit` of that paint: reload, publish, reopen (median of 3; each is undone untimed) |
| `catalog_load_ms` | `loader::load` of the catalog and its resources (median of 3) |
| `scene_build_ms` | `prepare` of the catalog's 64 × 64 view: the World and cell-pick scenes (median of 9) |
| `quads`, `cell_quads` | the World scene's and the cell-pick scene's quads |
| `peak_rss_mb` | the benchmark process's peak resident memory so far (`VmHWM`, Linux): run one size alone for its own |
| `draw_submit_ms`, `draw_finish_ms` | with `TILEWRIGHT_BENCH_GPU`: the shared renderer's offscreen `draw` of the World scene, and `draw` plus `finish` (median of 9 after 5 warm-up frames; no UI or overlays) |

`TILEWRIGHT_BENCH_SIDES` (default `13,45,90`), `TILEWRIGHT_BENCH_OBJECTS`
(default 32) and `TILEWRIGHT_BENCH_SIZE` (default `2048x2048`, which shows the
whole view at zoom 1) change the sizes. `VK_ICD_FILENAMES` picks the Vulkan
driver; the benchmark prints the adapter, backend, device type and driver
name it got. wgpu gives no driver version: the versions below come from
`vulkaninfo --summary`. Every open is warm-cache, since the files were just
written.

## Measurements

2026-12-05, release build, renderer 0.7.3, 64 × 64 view, 2048 × 2048
target, no GPU, Linux 7.0, Ryzen 9 9950X3D, worlds on ext4 (NVMe RAID), each
size run alone. Before is main at World 0.2.4 (full loads); after is World
0.2.5, whose edit path loads the next revision from the document's World
(see [below](#incremental-reload)). 32 objects per chunk:

| Chunks | Files | Source | Open | Edit preview | Commit | Scene build | Quads | Peak memory |
|---|---|---|---|---|---|---|---|---|
| 170 | 228 | 0.7 MB | 12 ms | 18 → 6 ms | 35 → 27 ms | 4.5 ms | 3,661 | 34 MB |
| 2,026 | 2,084 | 6.8 MB | 151 ms | 270 → 121 ms | 431 → 261 ms | 6.2 ms | 3,661 | 268 → 260 MB |
| 8,101 | 8,159 | 26.8 MB | 665 ms | 1,176-1,210 → 427 ms | 1,933-1,948 → 1,046-1,085 ms | 7.5 ms | 3,661 | 1.0 GB |

The 170- and 2,026-chunk rows are single runs of each, and the 8,101-chunk
row two runs of each. Open does not depend on this change: it is the same
full indexed load before and after (the 2,026-chunk open measured 151 ms
before and 188 ms after, single runs). Scene build and quads do not
change either. The scene build
and draw were measured on 2026-11-30 (renderer 0.7.2, World 0.2.2) on three
drivers, which were within about 10% of each other, except the scene build
on lavapipe (up to 12 ms). Draw of the same scene:

| Adapter | Backend, driver | Draw + submit | Draw + finish |
|---|---|---|---|
| NVIDIA GeForce RTX 3090 | Vulkan, NVIDIA 595.99.02 | 0.8-0.9 ms | 0.9-1.3 ms |
| AMD Ryzen 9 9950X3D iGPU (RADV RAPHAEL_MENDOCINO) | Vulkan, Mesa 26.0.8 RADV | 0.8 ms | 3.1 ms |
| llvmpipe (LLVM 21.1.8, 256 bits) | Vulkan, Mesa 26.0.8 lavapipe | 0.8-1.4 ms | 6.4-7.2 ms |

The worst case is set by bytes, not files: dense chunks. 180 objects per
chunk, run alone, 2026-12-05:

| Chunks | Files | Source | Open | Edit preview | Commit | Scene build | Peak memory |
|---|---|---|---|---|---|---|---|
| 4,901 | 4,959 | 62.8 MB | 1.8 s | 3.3 → 1.0 s | 5.6 → 2.6 s | 8.8 ms | 2.7 GB |
| 8,101 | 8,159 | 103 MB | refused: `source.budget` (over 64 MiB) | | | | |

What this says:

- Open grows with the world's source bytes: it parses the whole tree.
- Edit preview and commit still read and hash every file, but parse only
  what changed. A one-tile paint (edit preview, then commit) takes about
  1.5 s at 8,100 generated chunks, down from about 3.1 s, and about 3.6 s at
  the 64 MiB bound, down from about 9 s. The app is busy meanwhile.
- Most of a commit is now its reopen, a full load: the editor's document
  keeps World's reference index, which must come from the same read as its
  World, and World has no indexed incremental load.
- Scene build and draw barely grow with the world: the view is at most
  4,096 cells.

### Incremental reload

World 0.2.5's `load_next` and `plan_from` take a World loaded before as a
base. Every file is read and hashed again, so a change made by anyone is
found as a full load finds it, and the result, or the refusal, is the one a
full load gives. What they save is parsing: when no file outside the chunks
changed, a chunk whose bytes are those the base read is taken from the base.
The editor uses the document's World as the base:

| Load | Before | Now |
|---|---|---|
| Edit preview: the plan | full load (`plan_in`) | `plan_from` the document's World |
| Edit preview: the baseline check | full load | `load_next` from the document's World |
| Commit: the freshness check (`current_revision`, also the session's revision and reopen checks) | full load | `load_next` from the document's World |
| Commit: publish's check again | full load | `load_next` from the plan's World (inside World) |
| Commit: the reopen | full indexed load | full indexed load (unchanged) |
| `WorldDocument::reload` of an unindexed document (no production caller today: the reports, and the MCP server's refresh, open again with a full load) | full load | `load_next` from its World |

A base loaded under other JSONC limits than the load's options takes
nothing, with no sign. Each call uses the options the document was opened
with, the ones its World was loaded under, so the limits always match.
World gives no count of the chunks it takes, so
`the_edit_path_gives_what_full_loads_give`, which runs with the
workspace's tests, checks only that the results are the same, and
`the_edit_path_reuses_the_chunks_that_did_not_change`, ignored by default,
shows the reuse by time. On about 600 chunks of 64 objects it runs a full
load and the editor's path in turn, seven rounds each, and requires the
fastest revision check and edit preview to take under 0.6 of the fastest
full loads they replace. It prints both ratios to standard error. Run it
in release:

```sh
TMPDIR=/path/on/a/disk cargo test --release -p tilewright-editor-preview \
  --test large_worlds -- --ignored --nocapture the_edit_path_reuses_the_chunks_that_did_not_change
```

On the machine above (2026-12-05), three runs gave 0.28 for the revision
check (16-19 ms against 57-68 ms) and 0.27-0.28 for the edit preview
(31-32 ms against 112-115 ms).

## The native app's load budget

`tilewright_editor_document::prototype_load_options`, used by the native app
(`prototype`), the sandbox runner and lint's budget check, allows 16,384
files, 32,768 directory entries and 64 MiB (1 MiB, 65,536 values and 65,536
array items per document). One chunk is one file, so the old 256 files and
8 MiB refused worlds over about 200 chunks. The new budget:

- holds one plane at the preview's plane budget of 8,192 chunks and its
  definitions, or almost two such planes (the world's other files need
  room too);
- bounds the cost by bytes: at 64 MiB the worst accepted edit takes about
  3.6 s (about 9 s before World 0.2.5) and the benchmark peaks at about
  2.7 GB; the 8,100-chunk generated world is 27 MB;
- is still a bound: past it, World refuses the load with `source.budget`,
  and `lint` reports `world.over_editor_budget`.

The provisioning helper (`tools/provision-prototype.py`) copies the whole
tree, so it has room for that budget, the catalog's resources (64 MiB) and
the catalog (up to 1 MiB), with margin for assets the catalog does not name
and files World does not read: 65,536 entries and files, 160 MiB. It syncs every file: copying the 8,159-file world took
9.4 s here, so a session or sandbox start of a world at the file budget
takes about 20 s.

The preview's plane chunk budget (`PreviewLimits::maximum_chunks`, 8,192) is
unchanged: the scene build stays under 15 ms at 8,100 chunks, and a plane
past it is refused before any work.

## Larger than one view

The native app's view starts at the catalog's `view.bounds` and follows the
camera over a grid of windows of that size
([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#moving-view-window)), so the
cell budget, and with it the scene build and draw above, stays the same
however large the world is. Edits outside the catalog's view need its
`editing.area` ([ADR 0011](../decisions/0011-view-window-and-edit-area.md)).

`prepare` now looks up the chunks under the view by their key; it no longer
scans the plane's chunks for objects. That scan was never the cost: the
scene build is the same before and after (7.7-7.9 ms at 8,100 chunks). Of
its 6.3 ms on the 8,100-chunk world, placed objects take about 0.05 ms, the
terrain about 1.5 ms and the World and cell-pick compiles the rest. Caching
each chunk's object inputs by chunk digest would save less than that, so
`prepare` does not; the shared compile runs on the whole view each time, as
isometric depth order crosses chunks.
