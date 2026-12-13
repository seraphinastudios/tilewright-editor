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
| `commit_ms` | `History::commit` of that paint: freshness check, publish, reopen (median of 3; each is undone untimed) |
| `catalog_load_ms` | `loader::load` of the catalog and, since the sample's art fits the budget for loaded art, all its resources (median of 3) |
| `scene_build_ms` | `prepare` of the catalog's 64 × 64 view: the World and cell-pick scenes (median of 9) |
| `quads`, `cell_quads` | the World scene's and the cell-pick scene's quads |
| `transition_{stroke,fill,view}_*` | the result preview of painting sand on a 3-row stroke across the view, a 32 × 32 fill and the whole view ([OFFLINE-PROTOTYPE.md](OFFLINE-PROTOTYPE.md#result-preview-of-terrain-edits)): the cells, the derived tiles that change, the what-if resolution and comparison (`resolve_ms`) and the ghosts' compile (`ghost_ms`, median of 9 each), and the ghost quads |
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
size run alone. Before is main at World 0.2.5, whose edit path loads the
next revision from the document's World but whose commit reopens with a
full indexed load; after is World 0.2.6, whose reopen also loads from the
document's World and index (see [below](#incremental-reload)). Main and
the branch ran in turn, size by size. 32 objects per chunk:

| Chunks | Files | Source | Open | Edit preview | Commit | Scene build | Quads | Peak memory |
|---|---|---|---|---|---|---|---|---|
| 170 | 228 | 0.7 MB | 11-12 ms | 4.9 ms | 18 → 10.5 ms | 4.5-4.6 ms | 3,661 | 34 MB |
| 2,026 | 2,084 | 6.8 MB | 148-154 ms | 82-88 ms | 254 → 148 ms | 5.2-6.1 ms | 3,661 | 260 → 258 MB |
| 8,101 | 8,159 | 26.8 MB | 662-684 ms | 406-422 ms | 1,037-1,047 → 597-600 ms | 7.7-8.0 ms | 3,661 | 1,047-1,067 → 1,018-1,019 MB |

The 170- and 2,026-chunk rows are single runs of each, and the 8,101-chunk
row two runs of each; a range covers before and after where the change
does not touch the work. Open (a full indexed load), edit preview, scene
build and quads do not depend on this change. The commit falls by 42-47%
at every size here: its reopen now copies the unchanged chunks and their
references from the document's World and index instead of parsing them.
World 0.2.4's full loads, for comparison, took 1,176-1,210 ms for the
edit preview and 1,933-1,948 ms for the commit at 8,101 chunks. The scene
build and draw were measured on 2026-11-30 (renderer 0.7.2, World 0.2.2) on three
drivers, which were within about 10% of each other, except the scene build
on lavapipe (up to 12 ms). Draw of the same scene:

| Adapter | Backend, driver | Draw + submit | Draw + finish |
|---|---|---|---|
| NVIDIA GeForce RTX 3090 | Vulkan, NVIDIA 595.99.02 | 0.8-0.9 ms | 0.9-1.3 ms |
| AMD Ryzen 9 9950X3D iGPU (RADV RAPHAEL_MENDOCINO) | Vulkan, Mesa 26.0.8 RADV | 0.8 ms | 3.1 ms |
| llvmpipe (LLVM 21.1.8, 256 bits) | Vulkan, Mesa 26.0.8 lavapipe | 0.8-1.4 ms | 6.4-7.2 ms |

The worst case is set by bytes, not files: dense chunks. 180 objects per
chunk, each run alone, two runs of each, 2026-12-05:

| Chunks | Files | Source | Open | Edit preview | Commit | Scene build | Peak memory |
|---|---|---|---|---|---|---|---|
| 4,901 | 4,959 | 62.8 MB | 1.8 s | 0.9 s | 2.5 → 1.3-1.4 s | 8.5-8.7 ms | 2.66 → 2.41 GB |
| 8,101 | 8,159 | 103 MB | refused: `source.budget` (over 64 MiB) | | | | |

(The 8,101-chunk dense world was not run again: its refusal comes before
any of this.)

What this says:

- Open grows with the world's source bytes: it parses the whole tree.
- Edit preview and commit still read and hash every file, but parse only
  what changed. A one-tile paint (edit preview, then commit) takes about
  1.0 s at 8,100 generated chunks, down from about 1.45 s with World 0.2.5
  and 3.1 s with World 0.2.4, and about 2.2 s at the 64 MiB bound, down
  from about 3.4 s and 9 s. The app is busy meanwhile.
- The commit's reopen keeps the World and its reference index from one
  read: World's `load_indexed_next` takes them from the document's World
  and index and gives what a full indexed load gives. What remains per
  edit is reading and hashing every file, parsing the changed chunks,
  copying the others, and sorting every reference again.
- Scene build and draw barely grow with the world: the view is at most
  4,096 cells.

### Incremental reload

World's `load_next` and `plan_from` (0.2.5) and `load_indexed_next` (0.2.6)
take a World loaded before as a base; `load_indexed_next` also takes the
index loaded with it. Every file is read and hashed again, so a change made by anyone is
found as a full load finds it, and the result, or the refusal, is the one a
full load gives. What they save is parsing: when no file outside the chunks
changed, a chunk whose bytes are those the base read is taken from the base,
and an indexed load copies that chunk's references from the base index.
The editor uses the document's World as the base:

| Load | Before | Now |
|---|---|---|
| Edit preview: the plan | full load (`plan_in`) | `plan_from` the document's World |
| Edit preview: the baseline check | full load | `load_next` from the document's World |
| Commit: the freshness check (`current_revision`, also the session's revision and reopen checks) | full load | `load_next` from the document's World |
| Commit: publish's check again | full load | `load_next` from the plan's World (inside World) |
| Commit, undo and redo: the reopen (`WorldDocument::reload` of the History's indexed document) | full indexed load (World 0.2.5) | `load_indexed_next` from the document's World and index (World 0.2.6) |
| `WorldDocument::reload` of an unindexed document (no production caller today: the reports, and the MCP server's refresh, open again with a full load) | full load | `load_next` from its World |

A base loaded under other JSONC limits than the load's options takes
nothing, with no sign; so does an index that was not loaded with the base
World. Each call uses the options the document was opened with, the ones
its World and index were loaded under, and the document's World and index
come from one load, so reuse is always possible. World gives no count of
the chunks it takes, so the checks that run with the workspace's tests
compare results only: `the_edit_path_gives_what_full_loads_give` (the
preview), `the_reopen_after_commit_undo_and_redo_gives_what_a_full_indexed_load_gives`
(the World and index of each reopen; Unix only, as a History continues only
after a durable publication) and the document crate's
`an_indexed_reload_gives_the_world_and_index_a_full_indexed_load_gives`.
`the_edit_path_reuses_the_chunks_that_did_not_change`, ignored by default,
shows the reuse by time. On about 600 chunks of 64 objects it runs a full
load and the editor's path in turn, seven rounds each, and requires the
fastest revision check, edit preview and indexed reopen (after one chunk
changed on disk) to take under 0.6 of the fastest full loads they replace.
It prints the three ratios to standard error. Run it in release:

```sh
TMPDIR=/path/on/a/disk cargo test --release -p tilewright-editor-preview \
  --test large_worlds -- --ignored --nocapture the_edit_path_reuses_the_chunks_that_did_not_change
```

On the machine above (2026-12-05), three runs gave 0.28 for the revision
check (15.3-15.7 ms against 54.8-55.2 ms), 0.27-0.28 for the edit preview
(30.3-30.7 ms against 109.5-110.9 ms) and 0.33-0.35 for the indexed reopen
(21.7-22.4 ms against 64.7-65.0 ms).

## The native app's load budget

`tilewright_editor_document::prototype_load_options`, used by the native app
(`prototype`), the sandbox runner and lint's budget check, allows 65,536
files, 131,072 directory entries and 64 MiB (1 MiB, 65,536 values and 65,536
array items per document). It was 16,384 files and 32,768 entries until
sprite libraries ([ADR 0021](../decisions/0021-sprite-display.md)): one
prototype is one definition file, so a library at the catalog's bound of
16,384 prototypes needs that many files beside the world's own. One chunk is one file, so the old 256 files and
8 MiB refused worlds over about 200 chunks. The new budget:

- holds one plane at the preview's plane budget of 8,192 chunks beside a
  library of 16,384 prototype definitions several times over; a
  10,000-sprite world (20,061 files, 10,023 definitions) opens in 52-60 ms;
- bounds the cost by bytes: at 64 MiB the worst accepted edit takes about
  2.2 s (about 3.4 s with World 0.2.5, 9 s with 0.2.4) and the benchmark
  peaks at about 2.4 GB; the 8,100-chunk generated world is 27 MB;
- is still a bound: past it, World refuses the load with `source.budget`,
  and `lint` reports `world.over_editor_budget`.

The provisioning helper (`tools/provision-prototype.py`) copies the whole
tree, so it has room for that budget, a sprite library at the catalog's
bound (16,384 resources, about 640 MiB at 39 KiB a sprite) and the catalog
(up to 8 MiB), with margin for assets the catalog does not name and files
World does not read: 131,072 entries and files, 1 GiB. It syncs every file:
copying the 8,159-file world took 9.4 s here, and the 10,000-sprite world
(20,061 files, 405 MB) 24 s, so a session or sandbox start of a world with
a large library takes tens of seconds.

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
