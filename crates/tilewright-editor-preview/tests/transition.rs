// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The result preview of a terrain edit (`transition_preview`, `WhatIf`):
//! World's resolver over the what-if plane gives exactly what it gives
//! over the plane a real World transaction of the same cells leaves, and
//! the preview reports exactly the derived tiles that differ. Every world
//! is a temporary copy of the MIT neutral sample, changed as each test
//! says.
// Colours are copied, never computed, so they compare exactly.
#![allow(clippy::float_cmp)]

use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use tilewright_edit::PublishOptions;
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{
    DerivedChange, PreviewLimits, SelectionKey, TerrainEdit, WhatIf, loader, prepare,
    transition_preview,
};
use tilewright_editor_testkit::fixture_world;
use tilewright_source::{CHUNK_SIZE, TerrainSource, World};

struct Discard;
impl RecoveryStore for Discard {
    fn retain(&mut self, _inverse: &str) -> Result<(), String> {
        Ok(())
    }
}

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

/// A copy of the neutral sample, changed by `change`.
fn sample(change: impl FnOnce(&Path)) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("world");
    copy_tree(&fixture_world("prototype-neutral"), &root);
    change(&root);
    (directory, root)
}

/// Store `value` at the tiles `at` of chunk `[0, 0]`'s grid `edge`: hand
/// overrides on the grid the sample's transitions draw into.
fn overrides(at: &'static [[usize; 2]], value: &'static str) -> impl FnOnce(&Path) {
    move |root| {
        let path = root.join("planes/main/layers/0/0_0.jsonc");
        let mut chunk: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let mut rows = vec![vec!['.'; 32]; 32];
        for &[x, y] in at {
            rows[y][x] = 'o';
        }
        let rows: Vec<String> = rows
            .into_iter()
            .map(|row| row.into_iter().collect())
            .collect();
        chunk["terrain"]["edge"] = json!({"palette": {"o": value}, "rows": rows});
        fs::write(path, serde_json::to_string_pretty(&chunk).unwrap()).unwrap();
    }
}

/// The committed value of `grid` at `[x, y]`.
fn value(world: &World, grid: &str, [x, y]: [i64; 2]) -> Option<String> {
    let profile = world.profile();
    let ground = profile.ground_layers.iter().position(|g| g == grid)?;
    let side = i64::from(CHUNK_SIZE);
    let chunk = world.planes()["main"]
        .chunks
        .get(&(0, x.div_euclid(side), y.div_euclid(side)))?;
    let index = usize::try_from(y.rem_euclid(side) * side + x.rem_euclid(side)).unwrap();
    chunk.ground.get(ground)?.value(index).map(str::to_owned)
}

/// The world a real World transaction leaves after setting `cells` of
/// `floor` to `target`, each expecting its committed value.
fn edited(root: &Path, cells: &[[i64; 2]], target: Option<&str>) -> std::sync::Arc<World> {
    let document = WorldDocument::open_prototype(root).unwrap();
    let cells: Vec<Value> = cells
        .iter()
        .map(|&at| json!({"at": at, "value": target, "expect": value(document.world(), "floor", at)}))
        .collect();
    let transaction = json!({
        "format": "tilewright.transaction/1",
        "operations": [{"op": "terrain.set", "plane": "main", "layer": 0, "grid": "floor", "cells": cells}],
    })
    .to_string();
    let mut history = History::new(document);
    let revision = history.document().revision();
    history
        .prepare(revision, "test", &transaction)
        .expect("prepare");
    history
        .commit(
            &mut Discard,
            &PublishOptions {
                unchecked_access: true,
            },
        )
        .expect("commit");
    history.document().world().clone()
}

/// Every ground layer's resolved tiles of chunk `(cx, cy)` of `source`.
fn resolved<S: TerrainSource + ?Sized>(
    world: &World,
    source: &S,
    cx: i64,
    cy: i64,
) -> Vec<Vec<Option<String>>> {
    let transitions = world.profile().transitions.as_deref().unwrap();
    let chunk = transitions.resolve_chunk(source, 0, cx, cy);
    (0..chunk.ground_layers())
        .map(|ground| {
            (0..1024)
                .map(|index| chunk.value(ground, index).map(str::to_owned))
                .collect()
        })
        .collect()
}

/// The chunks around the edited cells: theirs and their eight neighbours.
fn around(cells: &[[i64; 2]]) -> BTreeSet<(i64, i64)> {
    let side = i64::from(CHUNK_SIZE);
    cells
        .iter()
        .flat_map(|[x, y]| {
            let (cx, cy) = (x.div_euclid(side), y.div_euclid(side));
            (-1..=1).flat_map(move |dy| (-1..=1).map(move |dx| (cx + dx, cy + dy)))
        })
        .collect()
}

/// The derived tiles inside `bounds` that differ between `before` and
/// `after`, in the preview's order: row-major tiles, then ground layers.
fn differences(before: &World, after: &World, bounds: [i64; 4]) -> Vec<DerivedChange> {
    let profile = before.profile();
    let terrain = profile.transitions.as_deref().unwrap().terrain_layer();
    let side = i64::from(CHUNK_SIZE);
    let mut changes = Vec::new();
    for y in bounds[1]..bounds[1] + bounds[3] {
        for x in bounds[0]..bounds[0] + bounds[2] {
            let (cx, cy) = (x.div_euclid(side), y.div_euclid(side));
            let index = usize::try_from(y.rem_euclid(side) * side + x.rem_euclid(side)).unwrap();
            let old = resolved(before, &before.planes()["main"], cx, cy);
            let new = resolved(after, &after.planes()["main"], cx, cy);
            for g in (0..profile.ground_layers.len()).filter(|&g| g != terrain) {
                if old[g][index] != new[g][index] {
                    changes.push(DerivedChange {
                        grid: profile.ground_layers[g].clone(),
                        at: [x, y],
                        before: old[g][index].clone(),
                        after: new[g][index].clone(),
                    });
                }
            }
        }
    }
    changes
}

/// A view around the sample's chunks, wide enough to hold every edit
/// below and its ring.
const BOUNDS: [i64; 4] = [-8, -4, 24, 16];

/// The what-if resolution of `cells` set to `target` equals the
/// resolution after the real transaction, chunk for chunk; and the
/// preview's changes are exactly the derived tiles that differ in view.
fn check(root: &Path, cells: &[[i64; 2]], target: Option<&str>) -> Vec<DerivedChange> {
    let before = WorldDocument::open_prototype(root).unwrap().world().clone();
    let after = edited(root, cells, target);
    let plane = &before.planes()["main"];
    let what_if = WhatIf::new(plane, 0, 2, 0, target, cells);
    for (cx, cy) in around(cells) {
        assert_eq!(
            resolved(&before, &what_if, cx, cy),
            resolved(&after, &after.planes()["main"], cx, cy),
            "chunk ({cx}, {cy}) of {cells:?} to {target:?}"
        );
    }
    let preview = transition_preview(
        &before,
        BOUNDS,
        &TerrainEdit {
            plane: "main",
            layer: 0,
            grid: "floor",
            value: target,
            cells,
        },
    )
    .unwrap();
    assert_eq!(preview.changes, differences(&before, &after, BOUNDS));
    preview.changes
}

#[test]
fn paint_fill_replace_and_erase_resolve_as_the_written_edit_does() {
    let (_directory, root) = sample(|_| {});
    // Sand over grass: grass edges appear on the new sand, and go from
    // the sand now under grass.
    let changes = check(&root, &[[2, 1], [3, 1], [2, 2], [3, 2]], Some("sand"));
    assert!(changes.iter().any(|c| c.after.is_some()));
    // Grass over sand, as a fill of a sand region would.
    let changes = check(&root, &[[4, 0], [5, 0], [6, 0], [7, 0]], Some("grass"));
    assert!(!changes.is_empty());
    // Every sand cell of the sample replaced with grass: edges go.
    let mut sand = Vec::new();
    for y in 0..6 {
        for x in 4..8 {
            if [x, y] != [6, 4] {
                sand.push([x, y]);
            }
        }
    }
    let changes = check(&root, &sand, Some("grass"));
    assert!(changes.iter().any(|c| c.after.is_none()));
    // An erase: the edges along the erased grass disappear.
    let changes = check(&root, &[[3, 1], [3, 2], [3, 3]], None);
    assert!(changes.iter().any(|c| c.after.is_none()));
    // Across the chunk boundary into chunk [-1, 0].
    check(&root, &[[-1, 2], [0, 2], [1, 2]], Some("sand"));
    // Into a chunk that does not exist yet, beside the sample's grass.
    let changes = check(&root, &[[2, -1], [3, -1]], Some("sand"));
    assert!(changes.iter().any(|c| c.at[1] == -1));
}

#[test]
fn nothing_outside_the_view_is_reported() {
    let (_directory, root) = sample(|_| {});
    let world = WorldDocument::open_prototype(&root)
        .unwrap()
        .world()
        .clone();
    let bounds = [0, 0, 4, 6];
    let preview = transition_preview(
        &world,
        bounds,
        &TerrainEdit {
            plane: "main",
            layer: 0,
            grid: "floor",
            value: Some("sand"),
            cells: &[[3, 1], [3, 2]],
        },
    )
    .unwrap();
    assert!(!preview.changes.is_empty());
    assert!(preview.changes.iter().all(|c| c.at[0] < 4));
    let whole = transition_preview(
        &world,
        BOUNDS,
        &TerrainEdit {
            plane: "main",
            layer: 0,
            grid: "floor",
            value: Some("sand"),
            cells: &[[3, 1], [3, 2]],
        },
    )
    .unwrap();
    assert!(whole.changes.iter().any(|c| c.at[0] >= 4));
}

#[test]
fn only_an_edit_of_the_terrain_layer_has_a_result_preview() {
    let (_directory, root) = sample(|_| {});
    let world = WorldDocument::open_prototype(&root)
        .unwrap()
        .world()
        .clone();
    let edit = |grid| TerrainEdit {
        plane: "main",
        layer: 0,
        grid,
        value: Some("grass_edge_15"),
        cells: &[[4, 1]],
    };
    assert!(transition_preview(&world, BOUNDS, &edit("edge")).is_none());
    assert!(transition_preview(&world, BOUNDS, &edit("nowhere")).is_none());
    assert!(
        transition_preview(
            &world,
            BOUNDS,
            &TerrainEdit {
                plane: "elsewhere",
                ..edit("floor")
            }
        )
        .is_none()
    );
}

#[test]
fn stale_overrides_in_the_edit_area_are_reported_with_what_the_rules_draw() {
    // (4, 1) and (5, 4) hold a hand-placed edge; (4, 1) is beside grass,
    // where the rules draw a grass edge of their own.
    let (_directory, root) = sample(overrides(&[[4, 1], [5, 4]], "grass_edge_15"));
    let (_plain_directory, plain) = sample(|_| {});
    let world = WorldDocument::open_prototype(&root)
        .unwrap()
        .world()
        .clone();
    // A repaint of the grass beside (4, 1): the override stays, and still
    // wins over the rules. (5, 4) is outside the edit's area.
    let cells = [[3, 0], [3, 1], [3, 2]];
    let preview = transition_preview(
        &world,
        BOUNDS,
        &TerrainEdit {
            plane: "main",
            layer: 0,
            grid: "floor",
            value: Some("grass"),
            cells: &cells,
        },
    )
    .unwrap();
    // What the rules alone draw there after the edit: the same edit on the
    // sample without the override.
    let after = edited(&plain, &cells, Some("grass"));
    let rule = resolved(&after, &after.planes()["main"], 0, 0)[1][32 + 4].clone();
    assert_eq!(preview.overrides.len(), 1, "{:?}", preview.overrides);
    let stale = &preview.overrides[0];
    assert_eq!(
        (stale.grid.as_str(), stale.at, stale.stored.as_str()),
        ("edge", [4, 1], "grass_edge_15")
    );
    assert_eq!(stale.rule, rule);
    assert_ne!(stale.rule.as_deref(), Some("grass_edge_15"));
    // The override's own tile does not change: it wins before and after.
    assert!(!preview.changes.iter().any(|c| c.at == [4, 1]));

    // An erase of the terrain under (5, 4): the rules draw nothing there,
    // and the hand tile stays.
    let preview = transition_preview(
        &world,
        BOUNDS,
        &TerrainEdit {
            plane: "main",
            layer: 0,
            grid: "floor",
            value: None,
            cells: &[[5, 4]],
        },
    )
    .unwrap();
    assert_eq!(preview.overrides.len(), 1);
    assert_eq!(preview.overrides[0].at, [5, 4]);
    assert_eq!(preview.overrides[0].rule, None);
}

#[test]
fn an_override_the_rules_would_draw_too_is_not_reported() {
    // Learn the rules' own edge at (4, 1), then store exactly that tile
    // there by hand.
    let (_plain_directory, plain) = sample(|_| {});
    let world = WorldDocument::open_prototype(&plain)
        .unwrap()
        .world()
        .clone();
    let ruled = resolved(&world, &world.planes()["main"], 0, 0)[1][32 + 4]
        .clone()
        .expect("the sample draws a grass edge at (4, 1)");
    let ruled: &'static str = Box::leak(ruled.into_boxed_str());
    let (_directory, root) = sample(overrides(&[[4, 1]], ruled));
    let world = WorldDocument::open_prototype(&root)
        .unwrap()
        .world()
        .clone();
    let preview = transition_preview(
        &world,
        BOUNDS,
        &TerrainEdit {
            plane: "main",
            layer: 0,
            grid: "floor",
            value: Some("sand"),
            cells: &[[5, 2]],
        },
    )
    .unwrap();
    assert!(preview.overrides.is_empty(), "{:?}", preview.overrides);
}

/// The sample prepared at its catalog's view.
fn prepared(root: &Path) -> (WorldDocument, tilewright_editor_preview::PreparedPreview) {
    let document = WorldDocument::open_prototype(root).unwrap();
    let limits = PreviewLimits::default();
    let (catalog, resources) = loader::load(document.source(), document.world(), limits).unwrap();
    let view = catalog.default_view(document.world(), 320, 240, 1);
    let prepared = prepare(document.world(), &catalog, &resources, &view, limits).unwrap();
    (document, prepared)
}

#[test]
fn ghosts_take_their_tiles_place_and_refuse_what_cannot_be_drawn() {
    let (_directory, root) = sample(|_| {});
    let document = WorldDocument::open_prototype(&root).unwrap();
    let limits = PreviewLimits::default();
    let (catalog, resources) = loader::load(document.source(), document.world(), limits).unwrap();
    let view = catalog.default_view(document.world(), 320, 240, 1);
    let prepared = prepare(document.world(), &catalog, &resources, &view, limits).unwrap();
    let world = document.world();
    let tint = [1.0, 1.0, 1.0, 0.5];
    // (5, 2) is sand with no edge: the ghost is a tile that has no quad in
    // the frame yet. It draws right after the tile's sand.
    let ghosts = prepared
        .ghost_quads(
            world,
            &catalog,
            &resources,
            &[("edge", [5, 2], "grass_edge_1")],
            tint,
        )
        .unwrap();
    assert!(!ghosts.is_empty());
    let sand = prepared
        .scene
        .quads()
        .iter()
        .filter(|quad| {
            matches!(prepared.picks.get(&quad.semantic_id),
                Some(SelectionKey::Cell { grid, x: 5, y: 2, .. }) if grid == "floor")
        })
        .map(|quad| (quad.depth, quad.painter_order))
        .max()
        .unwrap();
    for ghost in &ghosts {
        assert_eq!((ghost.depth, ghost.painter_order), sand);
        assert_eq!(ghost.color, tint);
        assert!(!ghost.pickable);
        assert_eq!(ghost.layer, tilewright_scene::Layer::World);
    }
    // An edge the frame already draws: the ghost draws right after it.
    let (edge_tile, edge_slot) = prepared
        .scene
        .quads()
        .iter()
        .find_map(|quad| match prepared.picks.get(&quad.semantic_id) {
            Some(SelectionKey::Cell { grid, x, y, .. }) if grid == "edge" => {
                Some(([*x, *y], (quad.depth, quad.painter_order)))
            }
            _ => None,
        })
        .expect("the sample draws an edge");
    let ghosts = prepared
        .ghost_quads(
            world,
            &catalog,
            &resources,
            &[("edge", edge_tile, "grass_edge_15")],
            tint,
        )
        .unwrap();
    assert!(
        ghosts
            .iter()
            .all(|ghost| (ghost.depth, ghost.painter_order) >= edge_slot)
    );
    // No art, or not a ground layer: refused, so the caller marks instead.
    assert!(
        prepared
            .ghost_quads(
                world,
                &catalog,
                &resources,
                &[("edge", [5, 2], "nothing")],
                tint
            )
            .is_err()
    );
    assert!(
        prepared
            .ghost_quads(
                world,
                &catalog,
                &resources,
                &[("item", [5, 2], "grass")],
                tint
            )
            .is_err()
    );
    // Copies of a tile taken away are its own quads, recoloured.
    let copies = prepared.tile_copies(&BTreeSet::from([("edge".to_owned(), edge_tile)]), tint);
    let own = prepared
        .scene
        .quads()
        .iter()
        .filter(|quad| {
            matches!(prepared.picks.get(&quad.semantic_id),
                Some(SelectionKey::Cell { grid, x, y, .. }) if grid == "edge" && [*x, *y] == edge_tile)
        })
        .count();
    assert_eq!(copies.len(), own);
    assert!(
        copies
            .iter()
            .all(|copy| copy.color == tint && !copy.pickable)
    );
}

#[test]
fn the_ghosts_of_a_whole_view_fit_the_scene_limits() {
    let (_directory, root) = sample(|_| {});
    let (document, prepared) = prepared(&root);
    let limits = PreviewLimits::default();
    let (catalog, resources) = loader::load(document.source(), document.world(), limits).unwrap();
    let every: Vec<(&str, [i64; 2], &str)> = (0..6)
        .flat_map(|y| (0..8).map(move |x| ("edge", [x, y], "grass_edge_15")))
        .collect();
    let ghosts = prepared
        .ghost_quads(document.world(), &catalog, &resources, &every, [1.0; 4])
        .unwrap();
    assert!(ghosts.len() >= every.len());
}

/// Times the result preview at the sample's own view, for a stroke across
/// it: `cargo test --release -p tilewright-editor-preview --test transition
/// -- --ignored --nocapture`. `docs/OFFLINE-PROTOTYPE.md` records the
/// numbers; the large view is timed by `large_worlds`.
#[test]
#[ignore = "a benchmark: run it in release with --ignored"]
fn transition_preview_sample_benchmark() {
    let (_directory, root) = sample(|_| {});
    let (document, prepared) = prepared(&root);
    let limits = PreviewLimits::default();
    let (catalog, resources) = loader::load(document.source(), document.world(), limits).unwrap();
    let world = document.world();
    // The scripted stroke preview's 3x3 brush from (1, 2) to (5, 2).
    let cells: Vec<[i64; 2]> = (1..4).flat_map(|y| (0..7).map(move |x| [x, y])).collect();
    let mut samples = Vec::new();
    let mut ghosts = 0;
    for _ in 0..50 {
        let start = Instant::now();
        let preview = transition_preview(
            world,
            [0, 0, 8, 6],
            &TerrainEdit {
                plane: "main",
                layer: 0,
                grid: "floor",
                value: Some("sand"),
                cells: &cells,
            },
        )
        .unwrap();
        let drawn: Vec<(&str, [i64; 2], &str)> = preview
            .changes
            .iter()
            .filter_map(|c| Some((c.grid.as_str(), c.at, c.after.as_deref()?)))
            .collect();
        ghosts = prepared
            .ghost_quads(world, &catalog, &resources, &drawn, [1.0; 4])
            .unwrap()
            .len();
        samples.push(start.elapsed().as_secs_f64() * 1e3);
    }
    samples.sort_by(f64::total_cmp);
    println!(
        "sample view 8x6, {} cells: transition_preview_ms={:.3} (median of 50), ghost quads {ghosts}",
        cells.len(),
        samples[samples.len() / 2]
    );
}
