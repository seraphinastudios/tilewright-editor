// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Large generated worlds (`docs/LARGE-WORLDS.md`): a check that the native
//! app's load budget opens a world past its old file cap, and a benchmark,
//! ignored by default, of the editor's world path at several sizes.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use tilewright_edit::PublishOptions;
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreparedPreview, PreviewLimits, ViewSpec, loader, prepare};
use tilewright_editor_testkit::{fixture_world, large_world_catalog, large_world_chunks};

/// The largest view the default preview limits allow: 4,096 cells.
const VIEW: [i64; 4] = [0, 0, 64, 64];

/// One floor tile of the sample's own chunk `[0, 0]`, grass to sand.
const PAINT: &str = r#"{"format":"tilewright.transaction/1","operations":[{"op":"terrain.set","plane":"main","layer":0,"grid":"floor","cells":[{"at":[2,2],"value":"sand","expect":"grass"}]}]}"#;

fn copy_tree(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The neutral sample grown to `side` × `side` chunks in a temporary
/// directory, with the view at [`VIEW`].
fn generated(side: u32, objects_per_chunk: u32) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("world");
    copy_tree(&fixture_world("prototype-neutral"), &root);
    for (path, text) in large_world_chunks(side, objects_per_chunk) {
        fs::write(root.join(path), text).unwrap();
    }
    let catalog = fs::read_to_string(root.join("preview.jsonc")).unwrap();
    fs::write(
        root.join("preview.jsonc"),
        large_world_catalog(&catalog, VIEW),
    )
    .unwrap();
    (directory, root)
}

fn files(root: &Path) -> usize {
    let mut count = 0;
    for entry in fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            count += files(&entry.path());
        } else {
            count += 1;
        }
    }
    count
}

fn bytes(root: &Path) -> u64 {
    let mut total = 0;
    for entry in fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            total += bytes(&entry.path());
        } else {
            total += entry.metadata().unwrap().len();
        }
    }
    total
}

fn view(document: &WorldDocument, width: u32, height: u32) -> (ViewSpec, PreparedPreview) {
    let limits = PreviewLimits::default();
    let (catalog, resources) =
        loader::load(document.source(), document.world(), limits).expect("catalog");
    let view = catalog.default_view(document.world(), width, height, 1);
    let prepared = prepare(document.world(), &catalog, &resources, &view, limits).expect("prepare");
    (view, prepared)
}

#[test]
fn the_generator_is_deterministic() {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    let chunks = large_world_chunks(3, 5);
    // The bytes are pinned, so benchmark rows stay comparable across
    // releases: a change to the generator is a deliberate update here.
    let mut digest = Sha256::new();
    for (path, text) in &chunks {
        digest.update(path.as_bytes());
        digest.update([0]);
        digest.update(text.as_bytes());
        digest.update([0]);
    }
    let mut hex = String::new();
    for byte in digest.finalize() {
        write!(hex, "{byte:02x}").unwrap();
    }
    assert_eq!(
        hex,
        "b36e1bac0c26cbadb6feca8b27357268d15ae12e83e168fff4e750e5471fe421"
    );
    // Every chunk but the sample's own [0, 0].
    assert_eq!(chunks.len(), 8);
    assert_eq!(chunks[0].0, "planes/main/layers/0/1_0.jsonc");
}

#[test]
fn the_native_app_opens_and_shows_a_world_past_its_old_file_cap() {
    // 16 × 16 chunks, one file each, and the sample's own files: more than
    // the 256 files the app's budget allowed before.
    let (_directory, root) = generated(16, 4);
    assert!(files(&root) > 256, "{}", files(&root));
    let document = WorldDocument::open_prototype(&root).unwrap();
    // The generated chunks and the sample's chunk [-1, 0].
    assert_eq!(document.world().planes()["main"].chunks.len(), 16 * 16 + 1);
    let (view, prepared) = view(&document, 1280, 800);
    assert_eq!(view.bounds, VIEW);
    assert!(!prepared.scene.quads().is_empty());
}

fn milliseconds(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

/// The fastest of `rounds` rounds of each of `full` and `incremental`, in
/// milliseconds, run in turn (full, incremental, full, ...), so that a slow
/// stretch of the machine falls on both. Noise only adds time, so the
/// fastest run is the steadiest measure of the work itself.
fn fastest_interleaved(
    rounds: usize,
    full: &mut dyn FnMut(),
    incremental: &mut dyn FnMut(),
) -> (f64, f64) {
    let (mut fastest_full, mut fastest_incremental) = (f64::INFINITY, f64::INFINITY);
    for _ in 0..rounds {
        let start = Instant::now();
        full();
        fastest_full = fastest_full.min(milliseconds(start));
        let start = Instant::now();
        incremental();
        fastest_incremental = fastest_incremental.min(milliseconds(start));
    }
    (fastest_full, fastest_incremental)
}

/// The world as a full load gives it, under the document's options.
fn full_load(document: &WorldDocument) -> tilewright_source::World {
    tilewright_source::load_edited_in(
        document.source(),
        &document.load_options(),
        &tilewright_source::Overlay::new(),
    )
    .unwrap()
}

/// The world and index as a full indexed load gives them, under the
/// document's options: what the reopen after a commit did before World
/// 0.2.6.
fn full_indexed_load(
    document: &WorldDocument,
) -> (tilewright_source::World, tilewright_source::ReferenceIndex) {
    tilewright_source::load_indexed_in(
        document.source(),
        &document.load_options(),
        &tilewright_source::Overlay::new(),
    )
    .unwrap()
}

/// What the edit preview did before World 0.2.5: the plan and the baseline
/// check of `PAINT` from full loads.
fn full_preview(document: &WorldDocument) -> tilewright_edit::Plan {
    use tilewright_edit::{Options, Transaction};
    use tilewright_source::Overlay;
    let transaction = Transaction::parse("reuse", PAINT).unwrap();
    let options = Options {
        load: document.load_options(),
        rebase: false,
    };
    let plan = tilewright_edit::plan_in(document.source(), &transaction, &options).unwrap();
    let before: Overlay = plan
        .files()
        .iter()
        .map(|file| (file.path.clone(), file.before.clone()))
        .collect();
    let baseline =
        tilewright_source::load_edited_in(document.source(), &document.load_options(), &before)
            .unwrap();
    assert_eq!(baseline.source_digest(), document.revision());
    plan.check_undo().unwrap();
    plan
}

/// The edit path plans and checks from the document's World (World's
/// `plan_from` and `load_next`), which only saves work: what it gives is
/// what full loads give.
#[test]
fn the_edit_path_gives_what_full_loads_give() {
    let (_directory, root) = generated(6, 16);
    let document = WorldDocument::open_prototype(&root).unwrap();
    assert_eq!(
        document
            .load_next(&tilewright_source::Overlay::new())
            .unwrap(),
        full_load(&document)
    );
    assert_eq!(
        document.current_revision().unwrap(),
        full_load(&document).source_digest()
    );
    let preview = tilewright_editor_commands::preview(&document, "reuse", PAINT).unwrap();
    let planned = full_preview(&document);
    assert_eq!(preview.world(), planned.world());
    assert_eq!(preview.files(), planned.files());
    assert_eq!(preview.sealed(), planned.sealed());
    assert_eq!(preview.inverse(), planned.inverse());
}

/// The reopen after a commit, undo or redo loads from the document's World
/// and index (World's `load_indexed_next`), which only saves work: each
/// reopened World and index are those of a full indexed load. A History
/// continues only after a durable publication, which Windows cannot give
/// (`tilewright-editor-commands`' history tests), so this runs on Unix; the
/// document crate's `an_indexed_reload_gives_the_world_and_index_a_full_indexed_load_gives`
/// checks the same reload on every platform.
#[cfg(unix)]
#[test]
fn the_reopen_after_commit_undo_and_redo_gives_what_a_full_indexed_load_gives() {
    let (_directory, root) = generated(6, 16);
    let document = WorldDocument::open_prototype(&root).unwrap();
    let mut history = History::new(document);
    let options = PublishOptions {
        unchecked_access: true,
    };
    let revision = history.document().revision();
    history.prepare(revision, "reuse", PAINT).unwrap();
    for step in 0..3 {
        if step == 1 {
            history.prepare_undo().unwrap();
        } else if step == 2 {
            history.prepare_redo().unwrap();
        }
        history.commit(&mut Discard, &options).unwrap();
        let (world, references) = full_indexed_load(history.document());
        assert_eq!(**history.document().world(), world, "step {step}");
        assert_eq!(
            history.document().references(),
            Some(&references),
            "step {step}"
        );
    }
}

/// The edit path takes the chunks whose bytes did not change from the
/// document's World, under the options that World was loaded with, rather
/// than parsing them again. World gives no count of the chunks it takes,
/// and its results are those of full loads, so the proof is time: on about
/// 600 chunks of 64 objects, the revision check, the edit preview and the
/// indexed reopen after one chunk changed cost well under the full loads
/// they replace. A base loaded under other limits
/// would take nothing and cost what a full load costs. Timing depends on
/// the machine, so this runs only by hand (`docs/LARGE-WORLDS.md`).
#[test]
#[ignore = "a benchmark: run it in release with --ignored (docs/LARGE-WORLDS.md)"]
fn the_edit_path_reuses_the_chunks_that_did_not_change() {
    let (_directory, root) = generated(24, 64);
    let document = WorldDocument::open_prototype(&root).unwrap();
    let (full_revision, revision) = fastest_interleaved(
        7,
        &mut || {
            full_load(&document);
        },
        &mut || {
            document.current_revision().unwrap();
        },
    );
    let (full_edit, edit) = fastest_interleaved(
        7,
        &mut || {
            full_preview(&document);
        },
        &mut || {
            tilewright_editor_commands::preview(&document, "reuse", PAINT).unwrap();
        },
    );
    // One chunk changes on disk, as a commit changes it; the document still
    // holds the revision before, as the History's does when it reopens.
    let chunk = root.join("planes/main/layers/0/0_0.jsonc");
    let text = fs::read_to_string(&chunk).unwrap() + "\n";
    fs::write(&chunk, text).unwrap();
    let (full_reopen, reopen) = fastest_interleaved(
        7,
        &mut || {
            full_indexed_load(&document);
        },
        &mut || {
            document.reload().unwrap();
        },
    );
    eprintln!(
        "revision check {revision:.1} ms, full load {full_revision:.1} ms, ratio {:.2}; edit preview {edit:.1} ms, full loads {full_edit:.1} ms, ratio {:.2}; indexed reopen {reopen:.1} ms, full indexed load {full_reopen:.1} ms, ratio {:.2}",
        revision / full_revision,
        edit / full_edit,
        reopen / full_reopen
    );
    assert!(
        revision < 0.6 * full_revision,
        "the revision check took {revision:.1} ms, a full load {full_revision:.1} ms"
    );
    assert!(
        edit < 0.6 * full_edit,
        "the edit preview took {edit:.1} ms, from full loads {full_edit:.1} ms"
    );
    assert!(
        reopen < 0.6 * full_reopen,
        "the indexed reopen took {reopen:.1} ms, a full indexed load {full_reopen:.1} ms"
    );
}

/// Accepts every inverse: the benchmark's worlds are disposable.
struct Discard;
impl RecoveryStore for Discard {
    fn retain(&mut self, _inverse: &str) -> Result<(), String> {
        Ok(())
    }
}

fn environment(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// Times the editor's world path on generated worlds and prints one line per
/// size. `docs/LARGE-WORLDS.md` says how to run it and records its numbers.
///
/// - `TILEWRIGHT_BENCH_SIDES`: chunks per side, comma separated (default
///   `13,45,90`: about 170, 2,000 and 8,100 chunks);
/// - `TILEWRIGHT_BENCH_OBJECTS`: objects per chunk (default 32, at most
///   1,024);
/// - `TILEWRIGHT_BENCH_GPU`: when set, also draws the prepared World scene
///   offscreen with the shared renderer and names its adapter;
/// - `TILEWRIGHT_BENCH_SIZE`: the camera's `WIDTHxHEIGHT` (default
///   `2048x2048`, which shows the whole view at zoom 1).
#[test]
#[ignore = "a benchmark: run it in release with --ignored (docs/LARGE-WORLDS.md)"]
#[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
fn large_world_benchmark() {
    let sides: Vec<u32> = environment("TILEWRIGHT_BENCH_SIDES")
        .unwrap_or_else(|| "13,45,90".into())
        .split(',')
        .map(|side| side.trim().parse().unwrap())
        .collect();
    let objects: u32 = environment("TILEWRIGHT_BENCH_OBJECTS").map_or(32, |n| n.parse().unwrap());
    let (width, height) = environment("TILEWRIGHT_BENCH_SIZE").map_or((2048, 2048), |size| {
        let (width, height) = size.split_once('x').unwrap();
        (width.parse().unwrap(), height.parse().unwrap())
    });
    let gpu = environment("TILEWRIGHT_BENCH_GPU").is_some();
    let mut renderer = gpu.then(|| {
        tilewright_render_wgpu::WgpuRenderer::new(tilewright_render_api::TargetDescriptor {
            kind: tilewright_render_api::TargetKind::Offscreen,
            width,
            height,
            backend: tilewright_render_api::BackendPreference::Automatic,
        })
        .expect("renderer")
    });
    if let Some(renderer) = &renderer {
        let adapter = renderer.adapter();
        // wgpu names the driver but gives no version: the doc takes it
        // from `vulkaninfo --summary`.
        println!(
            "adapter: {} ({}, {}), driver {}",
            adapter.name, adapter.backend, adapter.device_type, adapter.driver
        );
    }
    println!("camera {width}x{height}, view {VIEW:?}, {objects} objects per chunk");
    for side in sides {
        let (_directory, root) = generated(side, objects);
        let (source_files, source_bytes) = (files(&root), bytes(&root));
        let mut document = None;
        let open = median(
            (0..3)
                .map(|_| {
                    let start = Instant::now();
                    document = Some(WorldDocument::open_prototype(&root).expect("open"));
                    milliseconds(start)
                })
                .collect(),
        );
        let document = document.unwrap();
        let chunks = document.world().planes()["main"].chunks.len();
        let edit = median(
            (0..3)
                .map(|_| {
                    let start = Instant::now();
                    tilewright_editor_commands::preview(&document, "bench", PAINT)
                        .expect("edit preview");
                    milliseconds(start)
                })
                .collect(),
        );
        // Accept the edit, then undo it untimed, so each round starts from
        // the same tree.
        let mut history = History::new(document.clone());
        let options = PublishOptions {
            unchecked_access: true,
        };
        let commit = median(
            (0..3)
                .map(|_| {
                    let revision = history.document().revision();
                    history.prepare(revision, "bench", PAINT).expect("prepare");
                    let start = Instant::now();
                    history.commit(&mut Discard, &options).expect("commit");
                    let elapsed = milliseconds(start);
                    history.prepare_undo().expect("undo");
                    history.commit(&mut Discard, &options).expect("undo commit");
                    elapsed
                })
                .collect(),
        );
        let limits = PreviewLimits::default();
        let mut loaded = None;
        let catalog_load = median(
            (0..3)
                .map(|_| {
                    let start = Instant::now();
                    loaded = Some(
                        loader::load(document.source(), document.world(), limits).expect("catalog"),
                    );
                    milliseconds(start)
                })
                .collect(),
        );
        let (catalog, resources) = loaded.unwrap();
        let view = catalog.default_view(document.world(), width, height, 1);
        let mut prepared = None;
        let build = median(
            (0..9)
                .map(|_| {
                    let start = Instant::now();
                    prepared = Some(
                        prepare(document.world(), &catalog, &resources, &view, limits)
                            .expect("prepare"),
                    );
                    milliseconds(start)
                })
                .collect(),
        );
        let prepared = prepared.unwrap();
        print!(
            "chunks={chunks} files={source_files} source_mb={:.1} open_ms={open:.1} edit_preview_ms={edit:.1} commit_ms={commit:.1} catalog_load_ms={catalog_load:.2} scene_build_ms={build:.2} quads={} cell_quads={}",
            source_bytes as f64 / 1e6,
            prepared.scene.quads().len(),
            prepared.cell_scene.quads().len(),
        );
        // The result preview of a terrain edit (docs/OFFLINE-PROTOTYPE.md):
        // a 3-row stroke across the view, a 32 x 32 fill and the whole view.
        for (name, cells) in [
            (
                "stroke",
                (30..33)
                    .flat_map(|y| (0..64).map(move |x| [x, y]))
                    .collect::<Vec<[i64; 2]>>(),
            ),
            (
                "fill",
                (16..48)
                    .flat_map(|y| (16..48).map(move |x| [x, y]))
                    .collect(),
            ),
            (
                "view",
                (0..64).flat_map(|y| (0..64).map(move |x| [x, y])).collect(),
            ),
        ] {
            let (resolve, ghost, changes, quads) =
                transition_cost(&document, &catalog, &resources, &prepared, &cells);
            print!(
                " transition_{name}_cells={} transition_{name}_changes={changes} transition_{name}_resolve_ms={resolve:.2} transition_{name}_ghost_ms={ghost:.2} transition_{name}_ghost_quads={quads}",
                cells.len()
            );
        }
        if let Some(renderer) = &mut renderer {
            let request = tilewright_render_api::RenderRequest {
                scene: &prepared.scene,
                resources: prepared.resources.clone(),
            };
            let mut submitted = Vec::new();
            let mut finished = Vec::new();
            // Five warm-up frames upload the textures.
            for frame in 0..14 {
                let start = Instant::now();
                renderer.draw(&request).expect("draw");
                let draw = milliseconds(start);
                pollster::block_on(renderer.finish()).expect("finish");
                if frame >= 5 {
                    submitted.push(draw);
                    finished.push(milliseconds(start));
                }
            }
            print!(
                " draw_submit_ms={:.2} draw_finish_ms={:.2}",
                median(submitted),
                median(finished)
            );
        }
        // The process's peak so far: run one size alone for its own.
        match peak_resident_megabytes() {
            Some(peak) => println!(" peak_rss_mb={peak}"),
            None => println!(),
        }
    }
}

/// The median time of the result preview of painting sand on `cells`:
/// the what-if resolution and comparison, and the ghosts' compile; then
/// how many derived tiles change and how many ghost quads they make.
fn transition_cost(
    document: &WorldDocument,
    catalog: &tilewright_editor_preview::PreviewCatalog,
    resources: &tilewright_editor_preview::ReadyResources,
    prepared: &PreparedPreview,
    cells: &[[i64; 2]],
) -> (f64, f64, usize, usize) {
    let edit = tilewright_editor_preview::TerrainEdit {
        plane: "main",
        layer: 0,
        grid: "floor",
        value: Some("sand"),
        cells,
    };
    let mut preview = None;
    let resolve = median(
        (0..9)
            .map(|_| {
                let start = Instant::now();
                preview =
                    tilewright_editor_preview::transition_preview(document.world(), VIEW, &edit);
                milliseconds(start)
            })
            .collect(),
    );
    let preview = preview.expect("the sample has transitions");
    let drawn: Vec<(&str, [i64; 2], &str)> = preview
        .changes
        .iter()
        .filter_map(|change| Some((change.grid.as_str(), change.at, change.after.as_deref()?)))
        .collect();
    let mut quads = 0;
    let ghost = median(
        (0..9)
            .map(|_| {
                let start = Instant::now();
                quads = prepared
                    .ghost_quads(document.world(), catalog, resources, &drawn, [1.0; 4])
                    .expect("ghosts")
                    .len();
                milliseconds(start)
            })
            .collect(),
    );
    (resolve, ghost, preview.changes.len(), quads)
}

/// The process's peak resident set (`VmHWM`), on Linux.
fn peak_resident_megabytes() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    let kilobytes: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kilobytes / 1024)
}

#[test]
fn the_window_is_the_tile_of_a_grid_anchored_at_the_catalog_view() {
    use tilewright_editor_preview::follow_camera;
    let home = [0, 0, 8, 6];
    // Every tile of the catalog's view gives the catalog's view.
    for center in [[4.0, 3.0], [0.0, 0.0], [7.99, 5.99]] {
        assert_eq!(follow_camera(home, center), home);
    }
    assert_eq!(follow_camera(home, [8.0, 3.0]), [8, 0, 8, 6]);
    assert_eq!(follow_camera(home, [-0.5, 6.0]), [-8, 6, 8, 6]);
    assert_eq!(follow_camera(home, [100.25, -40.0]), [96, -42, 8, 6]);
    // Odd sizes and an offset view.
    assert_eq!(follow_camera([1, 1, 5, 3], [6.0, 4.0]), [6, 4, 5, 3]);
    assert_eq!(follow_camera([1, 1, 5, 3], [0.9, 0.9]), [-4, -2, 5, 3]);
    // A one-tile view is the tile itself.
    assert_eq!(follow_camera([3, 3, 1, 1], [10.5, -2.2]), [10, -3, 1, 1]);
    // Not a tile within ±2^53: the catalog's view.
    for center in [[f64::NAN, 3.0], [f64::INFINITY, 3.0], [4.0, 1e300]] {
        assert_eq!(follow_camera(home, center), home);
    }
    // A catalog view far from the centre: its grid still holds the tile.
    assert_eq!(
        follow_camera([i64::MAX - 8, 0, 8, 6], [0.0, 3.0]),
        [-1, 0, 8, 6]
    );
    // Arithmetic that would overflow: the catalog's view.
    let edge = [i64::MIN, 0, 8, 6];
    assert_eq!(follow_camera(edge, [4.0, 3.0]), edge);
}

/// The scene and picks of `catalog` at its view, as comparable values.
fn shown(
    document: &WorldDocument,
    catalog: &tilewright_editor_preview::PreviewCatalog,
    resources: &tilewright_editor_preview::ReadyResources,
) -> (String, String) {
    let limits = PreviewLimits::default();
    let view = catalog.default_view(document.world(), 2048, 2048, 1);
    let prepared = prepare(document.world(), catalog, resources, &view, limits).unwrap();
    (
        format!("{:?}", prepared.scene.quads()),
        format!("{:?} {:?}", prepared.picks, prepared.cell_picks),
    )
}

/// Makes the generated world isometric (32 x 16 diamonds).
fn isometric(root: &Path) {
    let path = root.join("profile/profile.jsonc");
    let mut profile: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    profile["projection"] =
        serde_json::json!({"kind": "isometric", "tile_width": 32, "tile_height": 16});
    fs::write(&path, serde_json::to_string_pretty(&profile).unwrap()).unwrap();
}

#[test]
fn a_moved_view_shows_what_a_catalog_with_those_bounds_shows() {
    for iso in [false, true] {
        let (_directory, root) = generated(4, 40);
        if iso {
            isometric(&root);
        }
        let limits = PreviewLimits::default();
        // Across the border of chunks [0..1] x [0..1].
        let bounds = [16, 16, 32, 32];
        let document = WorldDocument::open_prototype(&root).unwrap();
        let (catalog, resources) =
            loader::load(document.source(), document.world(), limits).unwrap();
        assert!(catalog.with_view_bounds([0, 0, 65, 64], limits).is_err());
        assert!(catalog.with_view_bounds([0, 0, 0, 1], limits).is_err());
        let moved = catalog.with_view_bounds(bounds, limits).unwrap();
        assert_eq!(moved.revision(), catalog.revision());
        assert_eq!(moved.home_bounds(), VIEW);
        loader::revalidate(document.source(), &moved, &resources, limits).unwrap();
        let text = fs::read_to_string(root.join("preview.jsonc")).unwrap();
        fs::write(
            root.join("preview.jsonc"),
            large_world_catalog(&text, bounds),
        )
        .unwrap();
        let (fresh, fresh_resources) =
            loader::load(document.source(), document.world(), limits).unwrap();
        let shown_moved = shown(&document, &moved, &resources);
        assert_eq!(
            shown_moved,
            shown(&document, &fresh, &fresh_resources),
            "{iso}"
        );
        // Generated objects of the three chunks under the view that the
        // generator wrote; chunk [0, 0] is the sample's own.
        let shows = |prefix: &str| shown_moved.1.contains(prefix);
        assert!(shows("o_0_1_") && shows("o_1_0_") && shows("o_1_1_"));
        assert!(!shows("o_0_0_"));
    }
}

#[test]
fn the_edit_area_decides_which_windows_edit() {
    let (_directory, root) = generated(2, 0);
    let limits = PreviewLimits::default();
    let document = WorldDocument::open_prototype(&root).unwrap();
    let catalog_with = |area: Option<serde_json::Value>| {
        let path = root.join("preview.jsonc");
        let mut catalog: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        catalog["view"]["bounds"] = serde_json::json!([0, 0, 8, 6]);
        match area {
            Some(area) => catalog["editing"]["area"] = area,
            None => {
                catalog["editing"].as_object_mut().unwrap().remove("area");
            }
        }
        fs::write(&path, serde_json::to_string_pretty(&catalog).unwrap()).unwrap();
        loader::load(document.source(), document.world(), limits).map(|loaded| loaded.0)
    };
    let editable = |catalog: &tilewright_editor_preview::PreviewCatalog, bounds| {
        catalog.with_view_bounds(bounds, limits).unwrap().editable()
    };
    // Absent: the catalog's own view only.
    let view = catalog_with(None).unwrap();
    assert!(view.editable() && !editable(&view, [8, 0, 8, 6]));
    let plane = catalog_with(Some(serde_json::json!("plane"))).unwrap();
    assert!(editable(&plane, [-800, 96, 8, 6]));
    let rectangle = catalog_with(Some(serde_json::json!([0, 0, 16, 12]))).unwrap();
    assert!(editable(&rectangle, [8, 6, 8, 6]) && !editable(&rectangle, [16, 0, 8, 6]));
    // Refused: a rectangle not holding the view, an empty one, another word.
    for bad in [
        serde_json::json!([1, 0, 16, 12]),
        serde_json::json!([0, 0, 12, 6]),
        serde_json::json!([-4, 0, 16, 6]),
        serde_json::json!([0, 0, 0, 6]),
        serde_json::json!([0, 0, 8]),
        serde_json::json!("world"),
    ] {
        assert!(catalog_with(Some(bad.clone())).is_err(), "{bad}");
    }
}
