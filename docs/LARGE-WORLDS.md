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

`crates/tilewright-editor-preview/tests/large_worlds.rs` holds a check that
runs with the workspace's tests (the app's budget opens and shows a
16 × 16-chunk world, past the old 256-file cap) and a benchmark that is
ignored by default. Run the benchmark in release:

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

2026-11-30, release build, renderer 0.7.2, World 0.2.2, 64 × 64 view,
2048 × 2048 target, Linux 7.0, Ryzen 9 9950X3D, worlds on ext4 (NVMe RAID).
32 objects per chunk:

| Chunks | Files | Source | Open | Edit preview | Commit | Scene build | Quads | Peak memory |
|---|---|---|---|---|---|---|---|---|
| 170 | 228 | 0.7 MB | 11 ms | 19 ms | 32 ms | 5.0 ms | 3,661 | |
| 2,026 | 2,084 | 6.8 MB | 142 ms | 288 ms | 454 ms | 7.8 ms | 3,661 | |
| 8,101 | 8,159 | 26.8 MB | 611 ms | 1,286 ms | 1,977 ms | 8.3 ms | 3,661 | 1.2 GB |

These are the RADV run; the other two drivers' runs are within about 10%,
except the scene build on lavapipe (up to 12 ms). Draw of the same scene:

| Adapter | Backend, driver | Draw + submit | Draw + finish |
|---|---|---|---|
| NVIDIA GeForce RTX 3090 | Vulkan, NVIDIA 595.99.02 | 0.8-0.9 ms | 0.9-1.3 ms |
| AMD Ryzen 9 9950X3D iGPU (RADV RAPHAEL_MENDOCINO) | Vulkan, Mesa 26.0.8 RADV | 0.8 ms | 3.1 ms |
| llvmpipe (LLVM 21.1.8, 256 bits) | Vulkan, Mesa 26.0.8 lavapipe | 0.8-1.4 ms | 6.4-7.2 ms |

The worst case is set by bytes, not files: dense chunks. 180 objects per
chunk, run alone:

| Chunks | Files | Source | Open | Edit preview | Commit | Scene build | Peak memory |
|---|---|---|---|---|---|---|---|
| 4,901 | 4,959 | 62.8 MB | 1.6 s | 3.5 s | 5.7 s | 14.8 ms | 3.1 GB |
| 8,101 | 8,159 | 103 MB | refused: `source.budget` (over 64 MiB) | | | | |

What this says:

- Open, edit preview and commit grow with the world's source bytes: every
  one loads the whole tree, an edit preview twice and a commit three times.
  Accepting a one-tile paint (edit preview, then commit) takes about 3 s at
  8,100 generated chunks and about 9 s at the 64 MiB bound, and the app is
  busy meanwhile. That is World's work
  (seraphinastudios/tilewright-world#48), not the editor's or the renderer's.
- Scene build and draw barely grow with the world: the view is at most
  4,096 cells.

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
  9 s and the benchmark peaks at about 3 GB; the 8,100-chunk generated world
  is 27 MB;
- is still a bound: past it, World refuses the load with `source.budget`,
  and `lint` reports `world.over_editor_budget`.

The provisioning helper (`tools/provision-prototype.py`) copies the whole
tree, so it has room for that budget, the catalog's resources (64 MiB) and
the catalog (up to 1 MiB), with margin for assets the catalog does not name
and files World does not read: 65,536 entries and files, 160 MiB. It syncs every file: copying the 8,159-file world took
9.4 s here, so a session start or a proposal's second copy of a world at the
file budget takes about 20 s.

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
