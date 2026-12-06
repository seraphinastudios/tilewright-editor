// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The notes of a ground erase: a [`Action::Paint`], [`Action::PaintStroke`]
//! or [`Action::FillTerrain`] whose `proto` is `None`, which writes the
//! empty value where the catalog grants erasing on the grid
//! (`editing.terrain[].erase`, `decisions/0014-erase.md`).
//!
//! An erase changes only its own grid. Two things about its result are
//! not visible from that grid alone, so the engine says them after it is
//! published (`Session::notes`):
//!
//! - On the terrain layer of the profile's transitions, the erased tiles
//!   may still hold hand-placed tiles on the layers transitions draw into.
//!   World's resolver keeps a stored cell, so those stay drawn; they are
//!   counted per grid.
//! - World deletes a chunk the change leaves wholly empty: no terrain on
//!   any grid, every height 0, no zones and no objects. The chunks deleted
//!   are counted; Undo restores them exactly.
//!
//! Both are read from the committed World and the prepared one, over the
//! active view only: an erase never reaches outside it.
use std::collections::BTreeSet;
use tilewright_editor_preview::PreviewCatalog;
use tilewright_source::World;

use crate::Action;
use crate::fill::ground_value;

/// The notes of `action` against the `committed` World it was prepared on
/// and the `prepared` World it leaves; none unless it is an erase.
pub(crate) fn notes(
    committed: &World,
    prepared: &World,
    catalog: &PreviewCatalog,
    action: &Action,
) -> Vec<String> {
    let (plane, layer, grid) = match action {
        Action::Paint {
            plane,
            layer,
            grid,
            proto: None,
            ..
        }
        | Action::PaintStroke {
            plane,
            layer,
            grid,
            proto: None,
            ..
        }
        | Action::FillTerrain {
            plane,
            layer,
            grid,
            proto: None,
            ..
        } => (plane.as_str(), *layer, grid.as_str()),
        _ => return Vec::new(),
    };
    let (view_plane, view_layer, [min_x, min_y, width, height]) = catalog.view();
    if plane != view_plane || layer != view_layer {
        return Vec::new();
    }
    let profile = committed.profile();
    let Some(index) = profile.ground_layers.iter().position(|g| g == grid) else {
        return Vec::new();
    };
    // The grids transitions draw into, when `grid` holds the painted
    // terrain: a stored cell there is a hand-placed tile.
    let outputs: BTreeSet<usize> = profile
        .transitions
        .as_deref()
        .filter(|transitions| transitions.terrain_layer() == index)
        .map(|transitions| {
            transitions
                .transitions()
                .iter()
                .map(tilewright_source::transitions::Transition::layer)
                .filter(|&output| output != index)
                .collect()
        })
        .unwrap_or_default();
    let mut kept = vec![0_usize; profile.ground_layers.len()];
    let mut chunks = BTreeSet::new();
    for dx in 0..width {
        for dy in 0..height {
            let (Some(x), Some(y)) = (min_x.checked_add(dx), min_y.checked_add(dy)) else {
                continue;
            };
            chunks.insert((x.div_euclid(32), y.div_euclid(32)));
            let value = |world, grid| ground_value(world, plane, layer, grid, [x, y]).ok()?;
            if outputs.is_empty()
                || value(committed, index).is_none()
                || value(prepared, index).is_some()
            {
                continue;
            }
            for &output in &outputs {
                if value(prepared, output).is_some() {
                    kept[output] += 1;
                }
            }
        }
    }
    let mut lines = Vec::new();
    for (output, count) in kept.into_iter().enumerate() {
        if count > 0 {
            lines.push(override_note(
                catalog,
                grid,
                &profile.ground_layers[output],
                count,
            ));
        }
    }
    let present = |world: &World, (cx, cy): (i64, i64)| {
        world
            .planes()
            .get(plane)
            .is_some_and(|p| p.chunks.contains_key(&(layer, cx, cy)))
    };
    let deleted = chunks
        .into_iter()
        .filter(|&chunk| present(committed, chunk) && !present(prepared, chunk))
        .count();
    if deleted > 0 {
        lines.push(format!(
            "Deletes {deleted} map {} the erase leaves wholly empty (no terrain, every height 0, no zones and no objects); Undo restores {}.",
            if deleted == 1 { "chunk" } else { "chunks" },
            if deleted == 1 { "it" } else { "them" },
        ));
    }
    lines
}

/// The note for `count` erased tiles of terrain layer `grid` that still
/// hold a hand-placed tile on `output`, a grid transitions draw into.
/// Erasing there needs that grid's own grant, so the note advises it only
/// where the catalog gives it.
fn override_note(catalog: &PreviewCatalog, grid: &str, output: &str, count: usize) -> String {
    let (tiles, hold, stays, them) = if count == 1 {
        ("tile", "holds a hand-placed tile", "stays", "it")
    } else {
        ("tiles", "hold hand-placed tiles", "stay", "them")
    };
    let advice = if catalog.editing().terrain_erase.contains(output) {
        format!("erase {them} on {output} to clear {them}")
    } else {
        format!(
            "clearing {them} needs the catalog to grant erase on {output} (editing.terrain erase)"
        )
    };
    format!(
        "Erase: {count} erased {tiles} of terrain layer {grid} still {hold} on grid {output}, which {stays} drawn; {advice}."
    )
}

#[cfg(test)]
mod tests {
    use crate::brush::{Brush, BrushShape, Stroke, StrokeTarget};
    use crate::{Actor, Session};
    use std::{fs, path::Path};
    use tilewright_editor_commands::History;
    use tilewright_editor_document::WorldDocument;
    use tilewright_editor_preview::{PreviewLimits, loader};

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

    /// The live preview of an erasing stroke, the road's corridor among
    /// them, is exactly the cells its release prepares.
    #[test]
    fn an_erasing_strokes_preview_is_what_its_release_prepares() {
        let dir = tempfile::tempdir().unwrap();
        copy_tree(
            &tilewright_editor_testkit::fixture_world("prototype-neutral"),
            dir.path(),
        );
        let catalog = dir.path().join("preview.jsonc");
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&catalog).unwrap()).unwrap();
        value["editing"]["terrain"][0]["erase"] = serde_json::json!(true);
        fs::write(&catalog, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
        let document = WorldDocument::open(dir.path()).unwrap();
        let (catalog, resources) = loader::load(
            document.source(),
            document.world(),
            PreviewLimits::default(),
        )
        .unwrap();
        let mut session = Session::new(
            History::new(document),
            catalog,
            resources,
            Actor::new("editor:prototype").unwrap(),
        );
        let (_, _, bounds) = session.catalog().view();
        let expected = session.history().document().revision();
        let brush = Brush {
            shape: BrushShape::Square,
            radius: 1,
        };
        // Across grass, sand and the empty cell (6, 4).
        let mut stroke = Stroke::begin(
            "main".into(),
            0,
            "floor".into(),
            StrokeTarget::Terrain(None),
            brush,
            expected,
            0,
            bounds,
        );
        for at in [[2, 4], [6, 4]] {
            stroke.stamp(at);
        }
        let preview = session.stroke_changes(&stroke).unwrap();
        assert!(!preview.contains(&[6, 4]));
        assert_eq!(preview.len() + 1, stroke.len());
        let action = stroke.into_action().unwrap();
        let sealed = session
            .dry_run(action, |prepared| prepared.change.sealed().to_owned())
            .unwrap();
        let sealed: serde_json::Value = serde_json::from_str(&sealed).unwrap();
        let cells: Vec<[i64; 2]> = sealed["operations"][0]["cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|cell| {
                assert!(cell["value"].is_null());
                [
                    cell["at"][0].as_i64().unwrap(),
                    cell["at"][1].as_i64().unwrap(),
                ]
            })
            .collect();
        assert_eq!(cells, preview);
    }
}
