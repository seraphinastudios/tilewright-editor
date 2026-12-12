// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Large sprite libraries (ADR 0021): a generated library of several
//! thousand prototypes loads within the preview's limits, one past them is
//! refused with a message that names the limit, and a benchmark, ignored by
//! default, of the catalog path at several library sizes.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewLimits, loader, prepare};
use tilewright_editor_testkit::{SpriteLibrary, fixture_world, sprite_library};

/// The generated library's chunk `[1, 0]`.
const VIEW: [i64; 4] = [32, 0, 32, 32];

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

/// The neutral sample with a generated library of `count` prototypes, of
/// which `placed` objects stand in the view, in a temporary directory.
fn generated(count: u32, placed: u32) -> (tempfile::TempDir, PathBuf, SpriteLibrary) {
    generated_in(count, placed, VIEW)
}

fn generated_in(
    count: u32,
    placed: u32,
    view: [i64; 4],
) -> (tempfile::TempDir, PathBuf, SpriteLibrary) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("world");
    copy_tree(&fixture_world("prototype-neutral"), &root);
    let library = sprite_library(count, placed);
    fs::create_dir_all(root.join("preview-assets/library")).unwrap();
    for (path, bytes) in &library.files {
        fs::write(root.join(path), bytes).unwrap();
    }
    let catalog = fs::read_to_string(root.join("preview.jsonc")).unwrap();
    fs::write(root.join("preview.jsonc"), library.catalog(&catalog, view)).unwrap();
    (directory, root, library)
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

/// Limits wide enough for any library the benchmark generates, so it
/// measures the loader's work rather than its refusals.
fn unbounded() -> PreviewLimits {
    PreviewLimits {
        maximum_catalog_bytes: 64 * 1024 * 1024,
        maximum_catalog_values: 4 * 1024 * 1024,
        maximum_entries: 65_536,
        maximum_total_resource_bytes: 4 * 1024 * 1024 * 1024,
        ..PreviewLimits::default()
    }
}

/// Times the catalog path on generated libraries and prints one line per
/// size. ADR 0021 records its numbers.
///
/// - `TILEWRIGHT_BENCH_LIBRARY`: prototypes per library, comma separated
///   (default `1024,4096,8192`);
/// - `TILEWRIGHT_BENCH_PLACED`: objects in the 32 × 32 view (default 1,024);
/// - `TILEWRIGHT_BENCH_DEFAULT_LIMITS`: when set, loads under
///   [`PreviewLimits::default`] instead of limits wide enough for any size.
///
/// Run one size alone for its own peak memory.
#[test]
#[ignore = "a benchmark: run it in release with --ignored (ADR 0021)"]
#[allow(clippy::cast_precision_loss)]
fn sprite_library_benchmark() {
    let counts: Vec<u32> = environment("TILEWRIGHT_BENCH_LIBRARY")
        .unwrap_or_else(|| "1024,4096,8192".into())
        .split(',')
        .map(|count| count.trim().parse().unwrap())
        .collect();
    let placed: u32 = environment("TILEWRIGHT_BENCH_PLACED").map_or(1024, |n| n.parse().unwrap());
    let limits = if environment("TILEWRIGHT_BENCH_DEFAULT_LIMITS").is_some() {
        PreviewLimits::default()
    } else {
        unbounded()
    };
    for count in counts {
        let (_directory, root, library) = generated(count, placed);
        let resource_bytes = library.resource_bytes();
        drop(library);
        let catalog_bytes = fs::metadata(root.join("preview.jsonc")).unwrap().len();
        // The catalog text's parse alone, under the loader's own bounds:
        // what a load that reads no resource file would still do.
        let text = fs::read_to_string(root.join("preview.jsonc")).unwrap();
        let parse = median(
            (0..3)
                .map(|_| {
                    let start = Instant::now();
                    tilewright_jsonc::Document::parse(
                        text.clone(),
                        &tilewright_jsonc::Limits {
                            max_input_bytes: limits.maximum_catalog_bytes,
                            max_values: limits.maximum_catalog_values,
                            max_array_items: limits.maximum_entries,
                            ..tilewright_jsonc::Limits::default()
                        },
                    )
                    .unwrap();
                    milliseconds(start)
                })
                .collect(),
        );
        drop(text);
        let start = Instant::now();
        let document = WorldDocument::open_prototype(&root).unwrap();
        let open = milliseconds(start);
        let (before, _) = resident_megabytes().unwrap_or_default();
        let mut loaded = None;
        let load = median(
            (0..3)
                .map(|_| {
                    loaded = None;
                    let start = Instant::now();
                    loaded = Some(
                        loader::load(document.source(), document.world(), limits).expect("catalog"),
                    );
                    milliseconds(start)
                })
                .collect(),
        );
        let (catalog, resources) = loaded.unwrap();
        let (after, _) = resident_megabytes().unwrap_or_default();
        let view = catalog.default_view(document.world(), 1280, 800, 1);
        assert_eq!(view.bounds, VIEW);
        let mut quads = 0;
        let scene = median(
            (0..9)
                .map(|_| {
                    let start = Instant::now();
                    let prepared = prepare(document.world(), &catalog, &resources, &view, limits)
                        .expect("prepare");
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
        let (_, peak) = resident_megabytes().unwrap_or_default();
        println!(
            "prototypes={count} resource_mb={:.1} catalog_kb={:.0} open_ms={open:.1} catalog_parse_ms={parse:.1} catalog_load_ms={load:.1} scene_build_ms={scene:.2} revalidate_ms={revalidate:.1} quads={quads} rss_before_load_mb={before} rss_after_load_mb={after} peak_rss_mb={peak}",
            resource_bytes as f64 / (1024.0 * 1024.0),
            catalog_bytes as f64 / 1024.0,
        );
    }
}
