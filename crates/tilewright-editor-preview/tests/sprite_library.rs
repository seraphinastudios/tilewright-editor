// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Large sprite libraries (ADR 0021): a catalog lists every resource, but
//! its art is read as views draw it and kept resident under a budget. A
//! generated library of 10,000 prototypes loads, one past the listing
//! bounds is refused with a message that names them, broken art draws as
//! placeholder art, and a benchmark, ignored by default, times the catalog
//! path at several library sizes.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{
    PreparedPreview, PreviewCatalog, PreviewLimits, ReadyResources, ViewSpec, catalog_parse_limits,
    loader,
};
use tilewright_editor_testkit::{
    SpriteLibrary, fixture_world, sprite_library, sprite_library_scaled,
};

/// The generated library's chunk `[1, 0]`.
const VIEW: [i64; 4] = [32, 0, 32, 32];
/// The neutral sample's own resources and prototypes.
const SAMPLE_ENTRIES: u32 = 23;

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

/// The neutral sample with `library` written into it, under `root`.
fn write(root: &Path, library: &SpriteLibrary) {
    copy_tree(&fixture_world("prototype-neutral"), root);
    fs::create_dir_all(root.join("preview-assets/library")).unwrap();
    for (path, bytes) in &library.files {
        fs::write(root.join(path), bytes).unwrap();
    }
    let catalog = fs::read_to_string(root.join("preview.jsonc")).unwrap();
    fs::write(root.join("preview.jsonc"), library.catalog(&catalog, VIEW)).unwrap();
}

/// A library of `count` prototypes, sides divided by `divisor`, with
/// `placed` objects in the view, in a temporary directory.
fn generated(count: u32, placed: u32, divisor: u32) -> (tempfile::TempDir, PathBuf, u64) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("world");
    let library = sprite_library_scaled(count, placed, divisor);
    write(&root, &library);
    (directory, root, library.resource_bytes())
}

fn opened(root: &Path, limits: PreviewLimits) -> (WorldDocument, PreviewCatalog, ReadyResources) {
    let document = WorldDocument::open_prototype(root).unwrap();
    let (catalog, resources) =
        loader::load(document.source(), document.world(), limits).expect("catalog");
    (document, catalog, resources)
}

fn view_of(document: &WorldDocument, catalog: &PreviewCatalog, bounds: [i64; 4]) -> ViewSpec {
    let mut view = catalog.default_view(document.world(), 1280, 800, 1);
    view.bounds = bounds;
    view
}

fn shown(
    document: &WorldDocument,
    catalog: &PreviewCatalog,
    resources: &ReadyResources,
    view: &ViewSpec,
    limits: PreviewLimits,
) -> Result<PreparedPreview, tilewright_editor_preview::PreviewError> {
    loader::prepare_view(
        document.source(),
        document.world(),
        catalog,
        resources,
        view,
        limits,
    )
}

fn codes(prepared: &PreparedPreview) -> Vec<&'static str> {
    prepared.diagnostics.iter().map(|d| d.code).collect()
}

#[test]
fn a_library_of_ten_thousand_sprites_loads_and_draws_within_the_default_bounds() {
    let limits = PreviewLimits::default();
    let (_directory, root, _) = generated(10_000, 1024, 8);
    let (document, catalog, resources) = opened(&root, limits);
    assert_eq!(catalog.resource_count(), 10_000 + SAMPLE_ENTRIES as usize);
    let prepared = shown(
        &document,
        &catalog,
        &resources,
        &catalog.default_view(document.world(), 1280, 800, 1),
        limits,
    )
    .unwrap();
    assert!(
        !codes(&prepared).iter().any(|code| code.contains("art")),
        "{:?}",
        codes(&prepared)
    );
    let frame = prepared.reference_frame().unwrap();
    assert!(frame.rgba8.chunks(4).any(|pixel| pixel[3] == 255));
}

#[test]
fn the_largest_listing_loads_and_one_more_entry_is_refused_by_name() {
    let limits = PreviewLimits::default();
    let most = u32::try_from(limits.maximum_entries).unwrap() - SAMPLE_ENTRIES;
    let (_directory, root, _) = generated(most, 0, 16);
    let (_, catalog, _) = opened(&root, limits);
    assert_eq!(catalog.resource_count(), limits.maximum_entries);
    let (_directory, root, _) = generated(most + 1, 0, 16);
    let document = WorldDocument::open_prototype(&root).unwrap();
    let error = loader::load(document.source(), document.world(), limits)
        .err()
        .unwrap();
    assert!(
        error
            .0
            .starts_with("the catalog is over the editor's bounds (jsonc.array_limit")
            && error
                .0
                .contains("at most 16384 resources, prototypes or other entries in one list"),
        "{error}"
    );
}

#[test]
fn a_catalog_over_its_byte_bound_is_refused_by_name() {
    let limits = PreviewLimits::default();
    let (_directory, root, _) = generated(8, 0, 16);
    let path = root.join("preview.jsonc");
    let mut text = fs::read_to_string(&path).unwrap();
    text.push_str(&" ".repeat(limits.maximum_catalog_bytes));
    fs::write(&path, &text).unwrap();
    let document = WorldDocument::open_prototype(&root).unwrap();
    let error = loader::load(document.source(), document.world(), limits)
        .err()
        .unwrap();
    assert_eq!(
        error.0,
        format!(
            "preview.jsonc is {} bytes, over the editor's 8388608 byte catalog bound",
            text.len()
        )
    );
}

#[test]
fn a_compact_one_line_catalog_loads_like_a_pretty_one() {
    let limits = PreviewLimits::default();
    let (_directory, root, _) = generated(4_000, 0, 16);
    let path = root.join("preview.jsonc");
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let compact = serde_json::to_string(&value).unwrap();
    assert!(compact.len() > 1 << 20, "{}", compact.len());
    fs::write(&path, compact).unwrap();
    let (_, catalog, _) = opened(&root, limits);
    assert_eq!(catalog.resource_count(), 4_000 + SAMPLE_ENTRIES as usize);
}

/// Limits whose budget for loaded art is `budget` bytes.
fn budgeted(budget: usize) -> PreviewLimits {
    PreviewLimits {
        maximum_total_resource_bytes: budget,
        ..PreviewLimits::default()
    }
}

#[test]
fn art_past_the_budget_is_read_as_views_draw_it_and_the_least_recently_used_goes() {
    let limits = budgeted(512 << 10);
    let (_directory, root, total) = generated(2_000, 1024, 8);
    assert!(total > 1 << 20, "{total}");
    let (document, catalog, resources) = opened(&root, limits);
    // More art than the budget: nothing is read at load.
    assert_eq!(resources.loaded(), (0, 0, 0));
    let left = view_of(&document, &catalog, [32, 0, 16, 32]);
    let right = view_of(&document, &catalog, [48, 0, 16, 32]);
    let first = shown(&document, &catalog, &resources, &left, limits).unwrap();
    let (after_left, count_left, _) = resources.loaded();
    assert!(count_left > 0 && after_left <= 512 << 10, "{after_left}");
    let frame = first.reference_frame().unwrap();
    // The right half needs other art; the left half's goes, oldest first,
    // until the art fits again.
    let second = shown(&document, &catalog, &resources, &right, limits).unwrap();
    let (after_right, _, _) = resources.loaded();
    assert!(after_right <= 512 << 10, "{after_right}");
    assert!(!codes(&second).iter().any(|code| code.contains("art")));
    // A view keeps drawing the art it was prepared with.
    assert_eq!(first.reference_frame().unwrap(), frame);
    // Revalidation rereads the art read so far, and only that: a change to
    // art no view has drawn is noticed when a view first reads it.
    fs::write(
        root.join("preview-assets/library/lib_01999.atx1"),
        b"changed",
    )
    .unwrap();
    loader::revalidate(document.source(), &catalog, &resources, limits).unwrap();
    // The object on the view's first tile draws lib_00002.
    let corner = view_of(&document, &catalog, [32, 0, 1, 1]);
    shown(&document, &catalog, &resources, &corner, limits).unwrap();
    let path = root.join("preview-assets/library/lib_00002.atx1");
    let mut bytes = fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&path, bytes).unwrap();
    assert!(loader::revalidate(document.source(), &catalog, &resources, limits).is_err());
}

#[test]
fn a_view_whose_art_alone_passes_the_budget_is_refused_by_name() {
    let limits = budgeted(64 << 10);
    let (_directory, root, _) = generated(2_000, 1024, 8);
    let (document, catalog, resources) = opened(&root, limits);
    let view = catalog.default_view(document.world(), 1280, 800, 1);
    let error = shown(&document, &catalog, &resources, &view, limits)
        .err()
        .unwrap();
    assert!(
        error.0.starts_with("the art this view draws needs ")
            && error
                .0
                .ends_with(" KiB, over the 64 KiB budget for loaded art"),
        "{error}"
    );
}

#[test]
fn broken_art_draws_placeholder_art_with_a_warning_and_never_refuses_the_view() {
    let limits = budgeted(256 << 10);
    let (_directory, root, _) = generated(2_000, 1024, 8);
    // lib_00002 is the first standing sprite, placed at the view's first
    // object tile.
    let path = root.join("preview-assets/library/lib_00002.atx1");
    let original = fs::read(&path).unwrap();
    let mut changed = original.clone();
    *changed.last_mut().unwrap() ^= 1;
    fs::write(&path, &changed).unwrap();
    let (document, catalog, resources) = opened(&root, limits);
    let view = view_of(&document, &catalog, [32, 0, 8, 8]);
    let prepared = shown(&document, &catalog, &resources, &view, limits).unwrap();
    let finding = prepared
        .diagnostics
        .iter()
        .find(|d| d.code == "preview.broken-art")
        .unwrap();
    assert_eq!(
        finding.message,
        "1 art file the view draws cannot be used, so placeholder art draws 1 object: preview-assets/library/lib_00002.atx1 (its SHA-256 differs from the catalog's)."
    );
    assert_eq!(resources.loaded().2, 1);
    // Nothing changed on disk since: editing goes on.
    loader::revalidate(document.source(), &catalog, &resources, limits).unwrap();
    // Fixing the file is a change: the session must reopen.
    fs::write(&path, &original).unwrap();
    assert!(
        loader::revalidate(document.source(), &catalog, &resources, limits)
            .unwrap_err()
            .0
            .contains("lib_00002.atx1; reopen required")
    );
}

fn milliseconds(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

/// The process's resident set now (`VmRSS`) and at its peak (`VmHWM`), in
/// MiB, on Linux.
fn resident_megabytes() -> Option<(u64, u64)> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let field = |name: &str| -> Option<u64> {
        let line = status.lines().find(|line| line.starts_with(name))?;
        let kilobytes: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kilobytes / 1024)
    };
    Some((field("VmRSS:")?, field("VmHWM:")?))
}

fn environment(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// Times the catalog path on generated libraries under the default limits
/// and prints one line per size. ADR 0021 records its numbers.
///
/// - `TILEWRIGHT_BENCH_LIBRARY`: prototypes per library, comma separated
///   (default `1024,4096,10000`);
/// - `TILEWRIGHT_BENCH_PLACED`: objects in the 32 × 32 view (default 1,024);
/// - `TILEWRIGHT_BENCH_OPEN`: when set, a world such a run kept, opened
///   instead of generating one (its `resource_mb` prints as 0), so the
///   memory is the editor's alone;
/// - `TILEWRIGHT_BENCH_KEEP`: when set, a directory to write each library's
///   world into and keep (`<dir>/library-<count>`), for timing other tools
///   on it.
///
/// Run one size alone for its own peak memory.
#[test]
#[ignore = "a benchmark: run it in release with --ignored (ADR 0021)"]
#[allow(clippy::cast_precision_loss, clippy::too_many_lines)]
fn sprite_library_benchmark() {
    let counts: Vec<u32> = environment("TILEWRIGHT_BENCH_LIBRARY")
        .unwrap_or_else(|| "1024,4096,10000".into())
        .split(',')
        .map(|count| count.trim().parse().unwrap())
        .collect();
    let placed: u32 = environment("TILEWRIGHT_BENCH_PLACED").map_or(1024, |n| n.parse().unwrap());
    let limits = PreviewLimits::default();
    for count in counts {
        let directory = tempfile::tempdir().unwrap();
        let root = environment("TILEWRIGHT_BENCH_KEEP").map_or_else(
            || directory.path().join("world"),
            |keep| Path::new(&keep).join(format!("library-{count}")),
        );
        // An existing world (`TILEWRIGHT_BENCH_OPEN`) is only opened, so
        // the process's memory is the editor's alone.
        let (root, resource_bytes) = if let Some(open) = environment("TILEWRIGHT_BENCH_OPEN") {
            (PathBuf::from(open), 0)
        } else {
            let library = sprite_library(count, placed);
            write(&root, &library);
            (root, library.resource_bytes())
        };
        let text = fs::read_to_string(root.join("preview.jsonc")).unwrap();
        let catalog_bytes = text.len();
        let parse = median(
            (0..3)
                .map(|_| {
                    let start = Instant::now();
                    tilewright_jsonc::Document::parse(text.clone(), &catalog_parse_limits(limits))
                        .unwrap();
                    milliseconds(start)
                })
                .collect(),
        );
        drop(text);
        let start = Instant::now();
        let document = WorldDocument::open_prototype(&root).unwrap();
        let open = milliseconds(start);
        let mut loaded = None;
        let mut first_view = Vec::new();
        let load = median(
            (0..3)
                .map(|_| {
                    loaded = None;
                    let start = Instant::now();
                    let (catalog, resources) =
                        loader::load(document.source(), document.world(), limits).expect("catalog");
                    let elapsed = milliseconds(start);
                    let view = catalog.default_view(document.world(), 1280, 800, 1);
                    let start = Instant::now();
                    shown(&document, &catalog, &resources, &view, limits).expect("view");
                    first_view.push(milliseconds(start));
                    loaded = Some((catalog, resources));
                    elapsed
                })
                .collect(),
        );
        let first_view = median(first_view);
        let (catalog, resources) = loaded.unwrap();
        let view = catalog.default_view(document.world(), 1280, 800, 1);
        assert_eq!(view.bounds, VIEW);
        let mut quads = 0;
        let scene = median(
            (0..9)
                .map(|_| {
                    let start = Instant::now();
                    let prepared = shown(&document, &catalog, &resources, &view, limits).unwrap();
                    let elapsed = milliseconds(start);
                    quads = prepared.scene.quads().len();
                    elapsed
                })
                .collect(),
        );
        let revalidate = median(
            (0..3)
                .map(|_| {
                    let start = Instant::now();
                    loader::revalidate(document.source(), &catalog, &resources, limits).unwrap();
                    milliseconds(start)
                })
                .collect(),
        );
        let (art, art_files, broken) = resources.loaded();
        let (rss, peak) = resident_megabytes().unwrap_or_default();
        println!(
            "prototypes={count} resource_mb={:.1} catalog_kb={:.0} open_ms={open:.1} catalog_parse_ms={parse:.1} catalog_load_ms={load:.1} first_view_ms={first_view:.1} view_ms={scene:.2} revalidate_ms={revalidate:.1} quads={quads} loaded_mb={:.1} loaded_files={art_files} broken={broken} rss_mb={rss} peak_rss_mb={peak}",
            resource_bytes as f64 / (1024.0 * 1024.0),
            catalog_bytes as f64 / 1024.0,
            art as f64 / (1024.0 * 1024.0),
        );
    }
}

#[test]
fn palette_thumbnails_are_read_as_their_rows_are_shown() {
    let limits = budgeted(256 << 10);
    let (_directory, root, _) = generated(2_000, 0, 8);
    let (document, catalog, resources) = opened(&root, limits);
    // Mapped, so a row keeps its thumbnail height, but not yet read.
    assert!(resources.prototype_has_art(&catalog, "lib_01234"));
    assert!(resources.prototype_texture(&catalog, "lib_01234").is_none());
    loader::ensure_prototypes(
        document.source(),
        &catalog,
        &resources,
        ["lib_01234", "lib_01235", "unmapped"],
        limits,
    );
    let (texture, _) = resources.prototype_texture(&catalog, "lib_01234").unwrap();
    assert!(resources.prototype_texture(&catalog, "lib_01235").is_some());
    assert_eq!(resources.loaded().1, 2);
    assert_eq!((texture.width, texture.height), (8, 8));
    // Broken art has no thumbnail, and its row the text height.
    fs::write(root.join("preview-assets/library/lib_01236.atx1"), b"ATX1").unwrap();
    loader::ensure_prototypes(
        document.source(),
        &catalog,
        &resources,
        ["lib_01236"],
        limits,
    );
    assert!(resources.prototype_texture(&catalog, "lib_01236").is_none());
    assert!(!resources.prototype_has_art(&catalog, "lib_01236"));
}

/// A request for `texture` as the renderer makes it.
fn request(
    texture: tilewright_render_world::TextureRef,
) -> tilewright_render_resources::ResourceRequest {
    tilewright_render_resources::ResourceRequest {
        id: texture.id,
        revision: texture.revision,
        digest: texture.digest,
        maximum_bytes: PreviewLimits::default().maximum_resource_bytes,
    }
}

#[test]
fn a_frame_keeps_the_thumbnails_it_took_when_later_rows_unload_them() {
    let limits = budgeted(64 << 10);
    let (_directory, root, _) = generated(2_000, 0, 1);
    let (document, catalog, resources) = opened(&root, limits);
    let view = view_of(&document, &catalog, [32, 0, 1, 1]);
    let prepared = shown(&document, &catalog, &resources, &view, limits).unwrap();
    // lib_00006 is 128 x 128 (64 KiB and 12 bytes): over the budget alone,
    // so a row of it never loads; lib_00002 and lib_00003 are 64 x 64.
    loader::ensure_prototypes(
        document.source(),
        &catalog,
        &resources,
        ["lib_00002"],
        limits,
    );
    let (texture, art) = resources.prototype_texture(&catalog, "lib_00002").unwrap();
    let frame = loader::with_art(
        prepared.resources.clone(),
        [(texture.id.0, (texture, art))].into_iter().collect(),
    );
    // Later rows in the same frame take the room: lib_00002 is unloaded,
    // but the frame still serves it.
    for proto in ["lib_00003", "lib_00010", "lib_00011", "lib_00018"] {
        loader::ensure_prototypes(document.source(), &catalog, &resources, [proto], limits);
    }
    assert!(resources.prototype_texture(&catalog, "lib_00002").is_none());
    assert!(frame.load(request(texture)).is_ok());
    assert!(prepared.resources.load(request(texture)).is_err());
    loader::ensure_prototypes(
        document.source(),
        &catalog,
        &resources,
        ["lib_00006"],
        limits,
    );
    assert!(resources.prototype_texture(&catalog, "lib_00006").is_none());
}

#[test]
fn rows_never_unload_the_views_art() {
    let limits = budgeted(48 << 10);
    // One placed object: in a full chunk the tall art of the tiles in front
    // of a one-tile view reaches into it (ADR 0021).
    let (_directory, root, _) = generated(2_000, 1, 1);
    let (document, catalog, resources) = opened(&root, limits);
    // The view's first tile draws lib_00002, 16 KiB.
    let view = view_of(&document, &catalog, [32, 0, 1, 1]);
    shown(&document, &catalog, &resources, &view, limits).unwrap();
    for proto in [
        "lib_00003",
        "lib_00010",
        "lib_00011",
        "lib_00018",
        "lib_00019",
    ] {
        loader::ensure_prototypes(document.source(), &catalog, &resources, [proto], limits);
    }
    assert!(resources.prototype_texture(&catalog, "lib_00002").is_some());
    assert!(resources.loaded().0 <= 48 << 10);
}

#[test]
fn ghosts_keep_their_art_when_rows_unload_it() {
    // The sample's whole art is 93 KiB: with a budget below it, nothing
    // loads at open.
    let limits = budgeted(40 << 10);
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("world");
    copy_tree(&fixture_world("prototype-neutral"), &root);
    let (document, catalog, resources) = opened(&root, limits);
    let view = catalog.default_view(document.world(), 1280, 800, 1);
    let prepared = shown(&document, &catalog, &resources, &view, limits).unwrap();
    // An edge tile the view does not draw, loaded as a palette row would.
    loader::ensure_prototypes(
        document.source(),
        &catalog,
        &resources,
        ["grass_edge_9"],
        limits,
    );
    let (texture, _) = resources
        .prototype_texture(&catalog, "grass_edge_9")
        .unwrap();
    let quads = prepared
        .ghost_quads(
            document.world(),
            &catalog,
            &resources,
            &[("edge", [1, 1], "grass_edge_9")],
            [1.0; 4],
        )
        .unwrap();
    assert!(!quads.is_empty());
    let others: Vec<String> = (1..=15)
        .filter(|n| *n != 9)
        .map(|n| format!("grass_edge_{n}"))
        .collect();
    loader::ensure_prototypes(
        document.source(),
        &catalog,
        &resources,
        others.iter().map(String::as_str),
        limits,
    );
    assert!(
        resources
            .prototype_texture(&catalog, "grass_edge_9")
            .is_none()
    );
    // The prepared view holds the ghost's art.
    assert!(prepared.resources.load(request(texture)).is_ok());
}

#[test]
fn art_that_changes_after_it_was_unloaded_is_broken_art_when_next_shown() {
    // Room for either view's art (lib_00002 or lib_00003, 16 KiB each,
    // and the grass, 4 KiB), not both. Two placed objects, far apart: in a
    // full chunk the tall art in front of a small view reaches into it.
    let limits = budgeted(24 << 10);
    let (_directory, root, _) = generated(2_000, 2, 1);
    let (document, catalog, resources) = opened(&root, limits);
    let corner = view_of(&document, &catalog, [32, 0, 1, 1]);
    shown(&document, &catalog, &resources, &corner, limits).unwrap();
    // A view elsewhere unloads lib_00002.
    let other = view_of(&document, &catalog, [37, 1, 1, 1]);
    shown(&document, &catalog, &resources, &other, limits).unwrap();
    assert!(resources.prototype_texture(&catalog, "lib_00002").is_none());
    let path = root.join("preview-assets/library/lib_00002.atx1");
    let mut bytes = fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&path, bytes).unwrap();
    // Unloaded art is not checked: the change is not noticed yet.
    loader::revalidate(document.source(), &catalog, &resources, limits).unwrap();
    // Shown again, it is broken art: placeholder art and a warning.
    let prepared = shown(&document, &catalog, &resources, &corner, limits).unwrap();
    assert!(codes(&prepared).contains(&"preview.broken-art"));
    assert_eq!(resources.loaded().2, 1);
    loader::revalidate(document.source(), &catalog, &resources, limits).unwrap();
}

#[test]
fn revalidation_passes_with_broken_art_in_an_on_demand_view() {
    let limits = budgeted(256 << 10);
    let (_directory, root, _) = generated(2_000, 1024, 8);
    let path = root.join("preview-assets/library/lib_00002.atx1");
    let mut bytes = fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&path, bytes).unwrap();
    let (document, catalog, resources) = opened(&root, limits);
    let view = view_of(&document, &catalog, [32, 0, 8, 8]);
    for _ in 0..2 {
        let prepared = shown(&document, &catalog, &resources, &view, limits).unwrap();
        assert!(codes(&prepared).contains(&"preview.broken-art"));
        loader::revalidate(document.source(), &catalog, &resources, limits).unwrap();
    }
}

#[test]
fn a_changed_unloaded_thumbnail_is_broken_and_later_rows_still_load() {
    let limits = budgeted(64 << 10);
    let (_directory, root, _) = generated(2_000, 0, 1);
    let (document, catalog, resources) = opened(&root, limits);
    let ensure = |protos: &[&str]| {
        loader::ensure_prototypes(
            document.source(),
            &catalog,
            &resources,
            protos.iter().copied(),
            limits,
        );
    };
    ensure(&["lib_00002"]);
    assert!(resources.prototype_texture(&catalog, "lib_00002").is_some());
    // Other rows unload it (16 KiB each, a 64 KiB budget).
    ensure(&["lib_00003", "lib_00010", "lib_00011", "lib_00018"]);
    assert!(resources.prototype_texture(&catalog, "lib_00002").is_none());
    let path = root.join("preview-assets/library/lib_00002.atx1");
    let mut bytes = fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&path, bytes).unwrap();
    ensure(&["lib_00002", "lib_00019"]);
    assert!(resources.prototype_texture(&catalog, "lib_00002").is_none());
    assert!(!resources.prototype_has_art(&catalog, "lib_00002"));
    assert!(resources.prototype_texture(&catalog, "lib_00019").is_some());
}

#[test]
fn a_row_too_big_for_the_room_left_unloads_nothing() {
    // The view reserves 20 KiB: lib_00002 (64 x 64, 16 KiB) and the
    // sample's grass (4 KiB). Two 64 x 32 ground rows take 8 KiB each.
    // lib_00005 (96 x 128, 48 KiB) fits the 64 KiB budget on its own, but
    // not beside the view's art, even with every row unloaded.
    let limits = budgeted(64 << 10);
    // One placed object, so the view draws only its own tile's art.
    let (_directory, root, _) = generated(2_000, 1, 1);
    let (document, catalog, resources) = opened(&root, limits);
    let view = view_of(&document, &catalog, [32, 0, 1, 1]);
    shown(&document, &catalog, &resources, &view, limits).unwrap();
    let ensure = |protos: &[&str]| {
        loader::ensure_prototypes(
            document.source(),
            &catalog,
            &resources,
            protos.iter().copied(),
            limits,
        );
    };
    ensure(&["lib_00008", "lib_00009"]);
    let before = resources.loaded();
    ensure(&["lib_00005"]);
    assert_eq!(resources.loaded(), before);
    assert!(resources.prototype_texture(&catalog, "lib_00005").is_none());
    for proto in ["lib_00008", "lib_00009", "lib_00002"] {
        assert!(
            resources.prototype_texture(&catalog, proto).is_some(),
            "{proto}"
        );
    }
    // A row that fits once rows are unloaded does unload them: with
    // lib_00003 (16 KiB) loaded too, lib_00004 (64 x 96, 24 KiB) fits only
    // once lib_00008 and lib_00009, used least recently, are gone.
    ensure(&["lib_00003"]);
    ensure(&["lib_00004"]);
    for proto in ["lib_00004", "lib_00003", "lib_00002"] {
        assert!(
            resources.prototype_texture(&catalog, proto).is_some(),
            "{proto}"
        );
    }
    for proto in ["lib_00008", "lib_00009"] {
        assert!(
            resources.prototype_texture(&catalog, proto).is_none(),
            "{proto}"
        );
    }
}

#[test]
fn ghosts_hold_only_the_latest_plans_art() {
    let limits = budgeted(40 << 10);
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("world");
    copy_tree(&fixture_world("prototype-neutral"), &root);
    let (document, catalog, resources) = opened(&root, limits);
    let view = catalog.default_view(document.world(), 1280, 800, 1);
    let prepared = shown(&document, &catalog, &resources, &view, limits).unwrap();
    let ghost = |proto: &str| {
        loader::ensure_prototypes(document.source(), &catalog, &resources, [proto], limits);
        let (texture, _) = resources.prototype_texture(&catalog, proto).unwrap();
        prepared
            .ghost_quads(
                document.world(),
                &catalog,
                &resources,
                &[("edge", [1, 1], proto)],
                [1.0; 4],
            )
            .unwrap();
        texture
    };
    // Two edge tiles the view does not draw, one plan after the other.
    let first = ghost("grass_edge_9");
    let second = ghost("grass_edge_10");
    // Rows unload both from the cache; only the latest plan's is held.
    let others: Vec<String> = (1..=8).map(|n| format!("grass_edge_{n}")).collect();
    loader::ensure_prototypes(
        document.source(),
        &catalog,
        &resources,
        others.iter().map(String::as_str),
        limits,
    );
    assert!(
        resources
            .prototype_texture(&catalog, "grass_edge_9")
            .is_none()
    );
    assert!(
        resources
            .prototype_texture(&catalog, "grass_edge_10")
            .is_none()
    );
    assert!(prepared.resources.load(request(first)).is_err());
    assert!(prepared.resources.load(request(second)).is_ok());
    // An empty plan holds nothing.
    assert!(
        prepared
            .ghost_quads(document.world(), &catalog, &resources, &[], [1.0; 4])
            .unwrap()
            .is_empty()
    );
    assert!(prepared.resources.load(request(second)).is_err());
    // A refused plan holds nothing either.
    let second = ghost("grass_edge_10");
    assert!(prepared.resources.load(request(second)).is_ok());
    assert!(
        prepared
            .ghost_quads(
                document.world(),
                &catalog,
                &resources,
                &[("not_a_grid", [1, 1], "grass_edge_9")],
                [1.0; 4],
            )
            .is_err()
    );
    assert!(prepared.resources.load(request(second)).is_err());
}
