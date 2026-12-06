// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The result preview of a terrain edit (`transition_preview`, `WhatIf`):
//! World's resolver over the what-if plane gives exactly what it gives
//! over the plane World's own plan of a transaction of the same cells leaves, and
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
use tilewright_editor_commands::Preview;
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{
    DerivedChange, PreviewLimits, SelectionKey, TerrainEdit, WhatIf, loader, prepare,
    transition_preview,
};
use tilewright_editor_testkit::fixture_world;
use tilewright_source::{CHUNK_SIZE, TerrainSource, World};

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

/// What a real World transaction setting `cells` of `floor` to `target`,
/// each expecting its committed value, leaves: World's own plan of it, as
/// the editor prepares every change (`tilewright_editor_commands::preview`;
/// saving publishes exactly that plan's files).
fn edited(root: &Path, cells: &[[i64; 2]], target: Option<&str>) -> Preview {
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
    tilewright_editor_commands::preview(&document, "test", &transaction).expect("prepare")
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
    let after = after.world();
    let plane = &before.planes()["main"];
    let profile = before.profile();
    let terrain = profile.transitions.as_deref().unwrap().terrain_layer();
    let what_if = WhatIf::new(
        plane,
        0,
        profile.ground_layers.len(),
        terrain,
        target,
        cells,
    );
    for (cx, cy) in around(cells) {
        assert_eq!(
            resolved(&before, &what_if, cx, cy),
            resolved(after, &after.planes()["main"], cx, cy),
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
    assert_eq!(preview.changes, differences(&before, after, BOUNDS));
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
    let after = after.world();
    let rule = resolved(after, &after.planes()["main"], 0, 0)[1][32 + 4].clone();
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
    // the frame yet. Where it draws in the order is checked against real
    // frames by `ghosts_draw_where_the_real_tiles_draw`.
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
    for ghost in &ghosts {
        assert_eq!(ghost.color, tint);
        assert!(!ghost.pickable);
        assert_eq!(ghost.layer, tilewright_scene::Layer::World);
    }
    // An edge the frame already draws: the ghost draws after it.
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

/// Store `rows` of heights in chunk `[0, 0]`.
fn heights(rows: Vec<Vec<i32>>) -> impl FnOnce(&Path) {
    move |root| {
        let path = root.join("planes/main/layers/0/0_0.jsonc");
        let mut chunk: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        chunk["terrain"]["height"] = json!({ "rows": rows });
        fs::write(path, serde_json::to_string_pretty(&chunk).unwrap()).unwrap();
    }
}

/// The isometric projection.
fn isometric(root: &Path) {
    let path = root.join("profile/profile.jsonc");
    let mut profile: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    profile["projection"] = json!({"kind": "isometric", "tile_width": 32, "tile_height": 16});
    fs::write(&path, serde_json::to_string_pretty(&profile).unwrap()).unwrap();
}

/// Put the object `uid` on the render layer `layer`.
fn object_layer(uid: &'static str, layer: &'static str) -> impl FnOnce(&Path) {
    move |root| {
        let path = root.join("planes/main/layers/0/0_0.jsonc");
        let mut chunk: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        for object in chunk["objects"].as_array_mut().unwrap() {
            if object["uid"] == uid {
                object["layer"] = json!(layer);
            }
        }
        fs::write(path, serde_json::to_string_pretty(&chunk).unwrap()).unwrap();
    }
}

type QuadKey = (SelectionKey, u16);

/// The last quad of `quads` (in draw order) before position `end` whose
/// key is in `common`.
fn last_common<'a>(
    quads: impl Iterator<Item = &'a tilewright_scene::Quad>,
    picks: &std::collections::BTreeMap<tilewright_scene::SemanticId, SelectionKey>,
    common: &BTreeSet<QuadKey>,
) -> Option<QuadKey> {
    let mut last = None;
    for quad in quads {
        if let Some(key) = picks.get(&quad.semantic_id) {
            let key = (key.clone(), quad.part);
            if common.contains(&key) {
                last = Some(key);
            }
        }
    }
    last
}

/// Paint `cells` with `value` on the sample changed by `change`: every
/// ghost quad of the result preview draws after the same World quad as the
/// real tile does in the frame of the World the edit leaves, prepared and
/// compiled by the shared renderer, counting only the quads both frames
/// share (every tile but the changed derived tiles, and every object).
fn ghost_order_matches(change: impl FnOnce(&Path), cells: &[[i64; 2]], value: &str) {
    let (_directory, root) = sample(change);
    let limits = PreviewLimits::default();
    let document = WorldDocument::open_prototype(&root).unwrap();
    let (catalog, resources) = loader::load(document.source(), document.world(), limits).unwrap();
    let view = catalog.default_view(document.world(), 320, 240, 1);
    let before = prepare(document.world(), &catalog, &resources, &view, limits).unwrap();
    let preview = transition_preview(
        document.world(),
        view.bounds,
        &TerrainEdit {
            plane: "main",
            layer: 0,
            grid: "floor",
            value: Some(value),
            cells,
        },
    )
    .unwrap();
    let drawn: Vec<(&str, [i64; 2], &str)> = preview
        .changes
        .iter()
        .filter_map(|c| Some((c.grid.as_str(), c.at, c.after.as_deref()?)))
        .collect();
    assert!(!drawn.is_empty(), "the edit draws new derived tiles");
    let ghosts = before
        .ghost_quads(document.world(), &catalog, &resources, &drawn, [1.0; 4])
        .unwrap();
    let plan = edited(&root, cells, Some(value));
    let after = prepare(plan.world(), &catalog, &resources, &view, limits).unwrap();
    let keys = |prepared: &tilewright_editor_preview::PreparedPreview| -> BTreeSet<QuadKey> {
        prepared
            .scene
            .quads()
            .iter()
            .filter_map(|q| Some((prepared.picks.get(&q.semantic_id)?.clone(), q.part)))
            .collect()
    };
    let changed: BTreeSet<SelectionKey> = preview
        .changes
        .iter()
        .map(|c| SelectionKey::Cell {
            plane: "main".into(),
            layer: 0,
            grid: c.grid.clone(),
            x: c.at[0],
            y: c.at[1],
        })
        .collect();
    let common: BTreeSet<QuadKey> = keys(&before)
        .intersection(&keys(&after))
        .filter(|(key, _)| !changed.contains(key))
        .cloned()
        .collect();
    let offset = before.picks.keys().map(|id| id.0).max().unwrap_or(0);
    let mut checked = 0;
    for ghost in &ghosts {
        let index = usize::try_from(ghost.semantic_id.0 - offset - 1).unwrap();
        let (grid, [x, y], _) = drawn[index];
        let real = SelectionKey::Cell {
            plane: "main".into(),
            layer: 0,
            grid: grid.into(),
            x,
            y,
        };
        let slot = (ghost.depth, ghost.painter_order);
        // Before: everything up to and including the quad at its slot.
        let mut through = Vec::new();
        for quad in before.scene.quads() {
            if (quad.depth, quad.painter_order) > slot {
                break;
            }
            through.push(*quad);
        }
        let ghost_after = last_common(through.iter(), &before.picks, &common);
        // After: everything before the real tile's same part.
        let position = after
            .scene
            .quads()
            .iter()
            .position(|q| after.picks.get(&q.semantic_id) == Some(&real) && q.part == ghost.part)
            .expect("the real tile is drawn");
        let real_after = last_common(
            after.scene.quads()[..position].iter(),
            &after.picks,
            &common,
        );
        assert_eq!(
            ghost_after, real_after,
            "ghost of {real:?} part {}",
            ghost.part
        );
        checked += 1;
    }
    assert!(checked > 0);
}

#[test]
fn ghosts_draw_where_the_real_tiles_draw() {
    // Flat, top-down.
    ghost_order_matches(|_| {}, &[[0, 2], [1, 2], [2, 2]], "sand");
    // Lifted nearer rows: a nearer raised tile covers the ghost exactly
    // where it covers the real edge.
    let lifted = || {
        heights(
            (0..32)
                .map(|y| vec![if y >= 3 { 12 } else { 0 }; 32])
                .collect(),
        )
    };
    ghost_order_matches(lifted(), &[[0, 2], [1, 2], [2, 2]], "sand");
    // An object on the ground render layer below the edges, on a tile that
    // gets an edge.
    ghost_order_matches(object_layer("marker_2", "floor"), &[[0, 4], [1, 4]], "sand");
    // Isometric, flat and with heights.
    ghost_order_matches(isometric, &[[0, 2], [1, 2], [2, 2]], "sand");
    ghost_order_matches(
        |root| {
            isometric(root);
            lifted()(root);
        },
        &[[0, 2], [1, 2], [2, 2]],
        "sand",
    );
    ghost_order_matches(
        |root| {
            isometric(root);
            heights(
                (0..32)
                    .map(|y| (0..32).map(|x| (x + y) % 3 * 4).collect())
                    .collect(),
            )(root);
            object_layer("marker_2", "floor")(root);
        },
        &[[0, 4], [1, 4], [2, 3]],
        "sand",
    );
}

/// A third ground layer, `decor`, that no transition draws into, holding
/// `sand` at `(4, 2)` and `(3, 3)`, next to the grass.
fn with_decor(root: &Path) {
    let path = root.join("profile/profile.jsonc");
    let mut profile: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    profile["render_layers"] = json!(["floor", "edge", "decor", "item"]);
    profile["ground_layers"] = json!(["floor", "edge", "decor"]);
    fs::write(&path, serde_json::to_string_pretty(&profile).unwrap()).unwrap();
    let path = root.join("planes/main/layers/0/0_0.jsonc");
    let mut chunk: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let mut rows = vec![".".repeat(32); 32];
    rows[2].replace_range(4..5, "o");
    rows[3].replace_range(3..4, "o");
    chunk["terrain"]["decor"] = json!({"palette": {"o": "sand"}, "rows": rows});
    fs::write(path, serde_json::to_string_pretty(&chunk).unwrap()).unwrap();
}

#[test]
fn a_tile_on_a_ground_layer_no_transition_draws_into_is_no_override() {
    let (_directory, root) = sample(with_decor);
    let world = WorldDocument::open_prototype(&root)
        .unwrap()
        .world()
        .clone();
    for (cells, value) in [
        (&[[3, 1], [3, 2], [3, 3]][..], Some("sand")),
        (&[[3, 2], [3, 3]][..], None),
    ] {
        let preview = transition_preview(
            &world,
            BOUNDS,
            &TerrainEdit {
                plane: "main",
                layer: 0,
                grid: "floor",
                value,
                cells,
            },
        )
        .unwrap();
        assert!(preview.overrides.is_empty(), "{:?}", preview.overrides);
        assert!(preview.changes.iter().all(|c| c.grid == "edge"));
        assert!(!preview.changes.is_empty());
    }
    // The what-if resolution still equals World's, decor and all.
    check(&root, &[[3, 1], [3, 2], [3, 3]], Some("sand"));
}

/// Whether the blob model produces `pattern` when drawing `inside`
/// (World FORMAT.md, section 13): a corner bit only with both its sides
/// inside, and with neither outside.
fn blob_produces(inside: bool, pattern: u8) -> bool {
    [(2, 1, 4), (8, 4, 16), (32, 16, 64), (128, 64, 1)]
        .iter()
        .all(|&(corner, a, b)| {
            pattern & corner == 0
                || if inside {
                    pattern & a != 0 && pattern & b != 0
                } else {
                    pattern & a == 0 && pattern & b == 0
                }
        })
}

/// The sample's transitions replaced by one of `model` drawing `draw`:
/// outside, grass edges onto the sand; inside, sand edges inside the sand
/// where it meets anything else. Every pattern the model produces maps to
/// one of the sample's edge prototypes.
fn model(model: &'static str, draw: &'static str) -> impl FnOnce(&Path) {
    move |root| {
        let inside = draw == "inside";
        let patterns: Vec<u8> = (0..=255u8)
            .filter(|&p| {
                (inside || p != 0)
                    && match model {
                        "none" => p == 0,
                        "sides" | "corners" => p < 16,
                        _ => blob_produces(inside, p),
                    }
            })
            .collect();
        let tiles: serde_json::Map<String, Value> = patterns
            .iter()
            .map(|p| (p.to_string(), json!(format!("grass_edge_{}", p % 15 + 1))))
            .collect();
        let mut transition = json!({"draw": draw, "model": model, "layer": "edge", "tiles": tiles});
        if !inside {
            transition["with"] = json!(["sand"]);
        }
        let (sand, grass) = if inside {
            (json!([transition]), json!([]))
        } else {
            (json!([]), json!([transition]))
        };
        let document = json!({
            "format": "tilewright.transitions/1",
            "layer": "floor",
            "terrains": [
                {"id": "sand", "protos": ["sand"], "transitions": sand},
                {"id": "grass", "protos": ["grass"], "transitions": grass},
            ],
        });
        fs::write(
            root.join("profile/transitions.jsonc"),
            serde_json::to_string_pretty(&document).unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn every_model_resolves_as_the_written_edit_does() {
    // Edits at chunk corners and boundaries, along diagonals, into a
    // missing chunk, and an erase, for every model (`none` draws inside
    // only): the changed tiles never reach past the one-tile ring, and with
    // corners and blob they reach the diagonal neighbours.
    let edits: [(&[[i64; 2]], Option<&str>); 7] = [
        (&[[0, 0]], Some("sand")),
        (&[[-1, 0]], Some("sand")),
        (&[[3, 0], [4, 1], [5, 2]], Some("grass")),
        (&[[4, 5]], Some("grass")),
        (&[[2, -1], [3, -2]], Some("sand")),
        (&[[3, 3]], None),
        (&[[-1, 5], [0, 4]], Some("sand")),
    ];
    for (name, draw) in [
        ("none", "inside"),
        ("sides", "inside"),
        ("sides", "outside"),
        ("corners", "inside"),
        ("corners", "outside"),
        ("blob", "inside"),
        ("blob", "outside"),
    ] {
        let (_directory, root) = sample(model(name, draw));
        let mut diagonal = false;
        for (cells, value) in edits {
            let changes = check(&root, cells, value);
            for change in &changes {
                let near = cells
                    .iter()
                    .any(|&[x, y]| (change.at[0] - x).abs() <= 1 && (change.at[1] - y).abs() <= 1);
                assert!(
                    near,
                    "{name} {draw}: {change:?} beyond the ring of {cells:?}"
                );
                diagonal |= cells
                    .iter()
                    .all(|&[x, y]| (change.at[0] - x).abs() == 1 && (change.at[1] - y).abs() == 1);
            }
        }
        // Only corners and blob read the diagonal neighbours.
        if name == "corners" || name == "blob" {
            assert!(
                diagonal,
                "{name} {draw}: some change only diagonal to the edit"
            );
        }
    }
}
