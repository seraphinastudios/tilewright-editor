// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Place mode's area eraser through the application object and real SDL
//! pointer and key events: the Erase objects row, the press-drag-release
//! that records one `remove_objects` change, its preview from the engine's
//! own plan, and its refusals (decisions/0018-remove-objects.md). Every
//! world is a temporary copy of the MIT neutral sample, whose objects are
//! `marker_1` (3, 2), `marker_2` (1, 4), `gate_east` (7, 0) and
//! `gate_west` (0, 3), changed as each test says.
// Colours are copied, never computed, so they compare exactly.
#![allow(clippy::float_cmp)]
use super::acknowledge_ui;
use super::fixtures::{edit_json, saved};
use super::sculpt_mode::{drag, release};
use super::stamps::{press, press_widget, with_stamps};
use super::zones::{route, zone_application};
use crate::prototype::Application;
use crate::workspace_render::{REMOVAL_MARK, STROKE_PREVIEW_TINT};
use crate::workspace_ui::Control;
use sdl3::keyboard::Keycode;
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;
use tilewright_editor_preview::SelectionKey;
use tilewright_editor_ui::Action;
use tilewright_editor_ui::brush::{Brush, BrushShape};
use tilewright_editor_ui::remove_objects::Removal;
use tilewright_editor_ui::tools::ToolMode;

const MAIN: &str = "planes/main/layers/0/0_0.jsonc";

/// The 1280x800 application on the sample changed by `prepare`, in Place
/// mode entered with P, with a one-cell brush.
fn place_application(prepare: impl FnOnce(&Path)) -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = zone_application(prepare);
    press(&mut app, Keycode::P).unwrap();
    assert_eq!(app.tools.mode(), ToolMode::Place);
    app.tools.set_brush(Brush::default());
    acknowledge_ui(&mut app);
    (temporary, app)
}

/// [`place_application`] with Erase objects chosen through its row.
fn erasing_application(prepare: impl FnOnce(&Path)) -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = place_application(prepare);
    press_widget(&mut app, &Control::EraseObjects).unwrap();
    assert!(app.tools.erasing_objects());
    (temporary, app)
}

/// Append `objects` to chunk `0_0`.
fn with_objects(objects: Vec<serde_json::Value>) -> impl FnOnce(&Path) {
    move |root| {
        edit_json(root, MAIN, |chunk| {
            chunk["objects"].as_array_mut().unwrap().extend(objects);
        });
    }
}

/// The catalog without the gate's grant.
fn without_gate(root: &Path) {
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["editing"]["objects"]
            .as_array_mut()
            .unwrap()
            .retain(|grant| grant["proto"] != "gate");
    });
}

/// The sidebar's rows in full, before fitting: each text and control.
fn rows(app: &Application) -> Vec<(String, Option<Control>, bool, bool)> {
    app.inspector_rows().0
}

/// The prototypes and uids of the top-level objects on chunk `0_0`.
fn objects(app: &Application) -> Vec<(String, Option<String>)> {
    app.session.world().planes()["main"].chunks[&(0, 0, 0)]
        .objects
        .iter()
        .map(|object| (object.proto.clone(), object.uid.clone()))
        .collect()
}

fn uids(app: &Application) -> BTreeSet<String> {
    objects(app)
        .into_iter()
        .filter_map(|(_, uid)| uid)
        .collect()
}

/// The action of the step the last change saved became.
fn accepted(app: &Application) -> Action {
    app.session
        .applied_steps()
        .last()
        .and_then(|step| step.origin)
        .map(|origin| origin.action().clone())
        .unwrap()
}

/// The removals of the last saved change's sealed transaction, in order.
fn saved_removals(app: &Application) -> Vec<Removal> {
    let transaction: serde_json::Value = serde_json::from_str(saved(&app.session)).unwrap();
    transaction["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|operation| {
            assert_eq!(operation["op"], "object.remove");
            Removal {
                at: serde_json::from_value(operation["at"].clone()).unwrap(),
                index: serde_json::from_value(operation["index"].clone()).unwrap(),
                proto: operation["expect"]["proto"].as_str().unwrap().to_owned(),
                uid: operation["expect"]["uid"].as_str().map(str::to_owned),
            }
        })
        .collect()
}

/// The tiles the running erase marks: those its white copies cover, and
/// those that carry a red removal mark, read back through the prepared
/// cell picks.
fn marked(app: &mut Application) -> (BTreeSet<[i64; 2]>, BTreeSet<[i64; 2]>) {
    app.refresh_ui();
    let overlay = crate::prototype::stroke_overlay(app);
    let tile = |quad: &tilewright_scene::Quad| match app.prepared.cell_picks.get(&quad.semantic_id)
    {
        Some(SelectionKey::Cell { x, y, .. }) => [*x, *y],
        _ => panic!("a mark of no cell"),
    };
    let covered = overlay
        .iter()
        .filter(|quad| quad.color == STROKE_PREVIEW_TINT)
        .map(tile)
        .collect();
    let removed = overlay
        .iter()
        .filter(|quad| quad.color == REMOVAL_MARK)
        .map(tile)
        .collect();
    (covered, removed)
}

#[test]
fn the_erase_objects_row_comes_first_and_swaps_placing_for_the_brush() {
    let (_temporary, mut app) = place_application(|_| {});
    let texts: Vec<String> = rows(&app).into_iter().map(|row| row.0).collect();
    let header = texts
        .iter()
        .position(|text| text == "Place palette: click a tile")
        .unwrap();
    assert_eq!(texts[header + 1], "Erase objects (brush)");
    assert_eq!(texts[header + 2], "bush / item");
    // Not chosen, the brush rows are not laid out and ] does nothing.
    assert!(!texts.iter().any(|text| text.starts_with("Brush:")));
    press(&mut app, Keycode::RightBracket).unwrap();
    assert_eq!(app.tools.brush().radius, 0);
    // A press on the row chooses it: no prototype row is marked, the
    // pinned row says so and the brush keys work.
    press_widget(&mut app, &Control::EraseObjects).unwrap();
    assert!(app.tools.erasing_objects());
    let all = rows(&app);
    let row = all
        .iter()
        .find(|row| row.1 == Some(Control::EraseObjects))
        .unwrap();
    assert!(row.2 && row.3, "enabled and marked: {row:?}");
    assert!(
        all.iter()
            .filter(|row| matches!(row.1, Some(Control::PlacePalette(_))))
            .all(|row| !row.3)
    );
    assert!(all.iter().any(|row| row.0 == "Brush: square 1x1"));
    assert_eq!(
        app.status_label(),
        "Ready. Drag to erase the granted objects under the brush (square 1x1)."
    );
    press(&mut app, Keycode::RightBracket).unwrap();
    press(&mut app, Keycode::B).unwrap();
    assert_eq!(
        app.tools.brush(),
        Brush {
            shape: BrushShape::Circle,
            radius: 1
        }
    );
    app.refresh_ui();
    assert!(
        app.ui
            .widgets
            .iter()
            .any(|widget| widget.text == "Erasing objects")
    );
    // A tile click no longer places: nothing is saved by a press and a
    // release on empty ground.
    app.tools.set_brush(Brush::default());
    acknowledge_ui(&mut app);
    drag(&mut app, [5, 5], &[]);
    assert!(release(&mut app, [5, 5]).is_err());
    assert_eq!(app.session.applied_steps().len(), 0);
    // Choosing a prototype row ends it, and the chosen prototype is back.
    press_widget(&mut app, &Control::PlacePalette("lamp".into())).unwrap();
    assert!(!app.tools.erasing_objects());
    assert_eq!(app.tools.placement_choice(), Some("lamp"));
    assert_eq!(app.status_label(), "Ready. Click a tile to place lamp.");
}

#[test]
fn a_stamp_ends_erasing_and_erasing_ends_a_stamp() {
    let (_temporary, mut app) = erasing_application(with_stamps);
    app.control(Control::StampPalette("camp".into())).unwrap();
    assert!(!app.tools.erasing_objects());
    assert!(app.tools.stamp_chosen());
    app.control(Control::EraseObjects).unwrap();
    assert!(app.tools.erasing_objects());
    assert!(!app.tools.stamp_chosen());
    // R is Reopen again, not a turn: no stamp is chosen.
    assert!(app.tools.stamp_choice().is_none());
}

#[test]
fn one_drag_records_its_cells_as_one_change_and_undo_is_one_step() {
    let (_temporary, mut app) = erasing_application(|_| {});
    acknowledge_ui(&mut app);
    drag(&mut app, [0, 3], &[[1, 3]]);
    assert_eq!(
        app.status_label(),
        "Erasing objects on 2 tiles: 1 object to remove (1 gate); release to apply."
    );
    drag_on(&mut app, &[[1, 4]]);
    assert_eq!(
        app.status_label(),
        "Erasing objects on 3 tiles: 2 objects to remove (1 gate, 1 marker); release to apply."
    );
    release(&mut app, [1, 4]).unwrap();
    assert!(!app.tools.stroking());
    assert_eq!(
        accepted(&app),
        Action::RemoveObjects {
            plane: "main".into(),
            layer: 0,
            cells: vec![[0, 3], [1, 3], [1, 4]],
            protos: None,
            skip_layers: None,
            expected: match accepted(&app) {
                Action::RemoveObjects { expected, .. } => expected,
                _ => unreachable!(),
            },
        }
    );
    assert_eq!(app.session.applied_steps().len(), 1);
    assert_eq!(
        uids(&app),
        ["gate_east", "marker_1"].map(str::to_owned).into()
    );
    // The engine's summary note is the status line's.
    assert!(
        app.status_label().starts_with(
            "Changes saved. Removes 2 objects from 2 tiles: 1 gate, 1 marker. Freed uids gate_west, marker_2;"
        ),
        "{}",
        app.status_label()
    );
    // One Z brings both back.
    press(&mut app, Keycode::Z).unwrap();
    assert_eq!(
        uids(&app),
        ["gate_east", "gate_west", "marker_1", "marker_2"]
            .map(str::to_owned)
            .into()
    );
    press(&mut app, Keycode::Y).unwrap();
    assert_eq!(uids(&app).len(), 2);
}

/// More drag samples on the running gesture.
fn drag_on(app: &mut Application, through: &[[i64; 2]]) {
    for &[x, y] in through {
        let at = super::cell_pixel(app, x, y);
        crate::prototype::native_stroke_motion(
            app,
            at,
            true,
            super::BRUSH_WINDOW,
            super::BRUSH_WINDOW,
        )
        .unwrap();
    }
}

#[test]
fn the_preview_is_the_dispatch_stacks_included() {
    // A stack on (5, 1): a stone under a bush, and a lone marker on
    // (6, 1). (The desktop's preview refuses to open a World with an
    // object without a uid, so the engine's tests cover those.)
    let (_temporary, mut app) = erasing_application(with_objects(vec![
        json!({"uid": "stone_1", "proto": "stone", "layer": "item", "at": [5, 1]}),
        json!({"uid": "bush_1", "proto": "bush", "layer": "item", "at": [5, 1]}),
        json!({"uid": "marker_3", "proto": "marker", "layer": "item", "at": [6, 1]}),
    ]));
    app.tools.set_brush(Brush {
        shape: BrushShape::Square,
        radius: 1,
    });
    acknowledge_ui(&mut app);
    drag(&mut app, [6, 2], &[]);
    // The 3x3 square around (6, 2), clipped to the 8x6 view.
    let covered: BTreeSet<[i64; 2]> = (1..=3).flat_map(|y| (5..=7).map(move |x| [x, y])).collect();
    let plan = app.area_erase_plan().unwrap().unwrap();
    assert_eq!(
        plan.removals,
        vec![
            Removal {
                at: [5, 1],
                index: 1,
                proto: "bush".into(),
                uid: Some("bush_1".into())
            },
            Removal {
                at: [5, 1],
                index: 0,
                proto: "stone".into(),
                uid: Some("stone_1".into())
            },
            Removal {
                at: [6, 1],
                index: 0,
                proto: "marker".into(),
                uid: Some("marker_3".into())
            },
        ]
    );
    assert_eq!(marked(&mut app), (covered.clone(), [[5, 1], [6, 1]].into()));
    assert_eq!(
        app.status_label(),
        "Erasing objects on 9 tiles: 3 objects to remove (1 bush, 1 marker, 1 stone); release to apply."
    );
    // The same answer as asking the engine directly.
    let cells: Vec<[i64; 2]> = covered.iter().copied().collect();
    assert_eq!(
        app.session
            .remove_objects_changes(
                "main",
                0,
                &cells,
                (None, None),
                app.session.history().document().revision()
            )
            .unwrap(),
        plan
    );
    release(&mut app, [6, 2]).unwrap();
    assert_eq!(saved_removals(&app), plan.removals);
    assert!(
        objects(&app)
            .iter()
            .all(|(proto, _)| proto == "marker" || proto == "gate")
    );
    assert_eq!(objects(&app).len(), 4);
}

#[test]
fn ungranted_objects_stay_and_are_counted() {
    let (_temporary, mut app) = erasing_application(without_gate);
    acknowledge_ui(&mut app);
    drag(&mut app, [0, 3], &[[1, 4]]);
    assert_eq!(
        app.status_label(),
        "Erasing objects on 2 tiles: 1 object to remove (1 marker), 1 not granted stays; release to apply."
    );
    let (_, removed) = marked(&mut app);
    assert_eq!(removed, [[1, 4]].into());
    release(&mut app, [1, 4]).unwrap();
    assert!(uids(&app).contains("gate_west"));
    assert!(!uids(&app).contains("marker_2"));
    assert!(
        app.session
            .notes()
            .iter()
            .any(|note| note
                == "1 object on the covered tiles is not granted by the catalog and stays."),
        "{:?}",
        app.session.notes()
    );
    // Over the gate alone nothing can go: change.none, which counts it.
    acknowledge_ui(&mut app);
    drag(&mut app, [0, 3], &[]);
    assert_eq!(
        app.status_label(),
        "Erasing objects on 1 tile refused: object removal changes nothing: the covered tiles hold no object to remove; 1 object the catalog does not grant stays there."
    );
    assert!(release(&mut app, [0, 3]).is_err());
    assert_eq!(app.session.applied_steps().len(), 1);
}

#[test]
fn empty_ground_refuses_with_change_none_and_saves_nothing() {
    let (temporary, mut app) = erasing_application(|_| {});
    let chunk = temporary.path().join("world").join(MAIN);
    let before = std::fs::read(&chunk).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [5, 5], &[[6, 5]]);
    let refusal = "object removal changes nothing: the covered tiles hold no object to remove";
    assert_eq!(
        app.status_label(),
        format!("Erasing objects on 2 tiles refused: {refusal}.")
    );
    let (covered, removed) = marked(&mut app);
    assert_eq!(covered, [[5, 5], [6, 5]].into());
    assert!(removed.is_empty());
    let error = release(&mut app, [6, 5]).unwrap_err();
    assert!(error.contains(refusal), "{error}");
    assert!(!app.tools.stroking());
    assert_eq!(app.session.applied_steps().len(), 0);
    assert_eq!(std::fs::read(&chunk).unwrap(), before);
}

#[test]
fn more_than_the_cap_refuses_the_whole_stroke_with_its_count() {
    let stones: Vec<serde_json::Value> = (0..1025)
        .map(|index| json!({"uid": format!("stone_{index}"), "proto": "stone", "layer": "item", "at": [5, 1]}))
        .collect();
    let (temporary, mut app) = erasing_application(with_objects(stones));
    let chunk = temporary.path().join("world").join(MAIN);
    let before = std::fs::read(&chunk).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [5, 1], &[]);
    let refusal = "object removal refused: the covered tiles hold 1025 objects to remove, more than the 1024 one action removes; remove them in smaller areas";
    assert_eq!(
        app.status_label(),
        format!("Erasing objects on 1 tile refused: {refusal}.")
    );
    let error = release(&mut app, [5, 1]).unwrap_err();
    assert!(error.contains(refusal), "{error}");
    assert_eq!(app.session.applied_steps().len(), 0);
    assert_eq!(std::fs::read(&chunk).unwrap(), before);
}

#[test]
fn the_palette_filter_narrows_what_a_stroke_removes() {
    let (_temporary, mut app) = erasing_application(|_| {});
    app.control(Control::PaletteFilter).unwrap();
    app.tools.input("mark").unwrap();
    app.tools.release_filter();
    let row = rows(&app)
        .into_iter()
        .find(|row| row.1 == Some(Control::EraseObjects))
        .unwrap();
    assert_eq!(row.0, "Erase objects the filter matches");
    assert_eq!(
        app.status_label(),
        "Ready. Drag to erase only marker under the brush (square 1x1): the filter's matches."
    );
    acknowledge_ui(&mut app);
    drag(&mut app, [0, 3], &[[1, 4]]);
    assert_eq!(
        app.status_label(),
        "Erasing objects on 2 tiles (only marker): 1 object to remove (1 marker); release to apply."
    );
    release(&mut app, [1, 4]).unwrap();
    assert!(matches!(
        accepted(&app),
        Action::RemoveObjects { protos: Some(ref protos), .. } if protos == &["marker".to_owned()]
    ));
    assert!(uids(&app).contains("gate_west"));
    assert!(!uids(&app).contains("marker_2"));
    // A filter that keeps no granted prototype erases nothing: the press
    // is refused in words.
    app.control(Control::PaletteFilter).unwrap();
    app.tools.input("zzz").unwrap();
    app.tools.release_filter();
    // The saved change's line stays until the next edit; the ready line
    // under it says why a press would be refused.
    assert_eq!(
        app.area_erase_ready().unwrap(),
        "Erase objects: No granted prototype matches the filter: clear it to erase every granted object."
    );
    acknowledge_ui(&mut app);
    let pixel = super::cell_pixel(&mut app, 3, 2);
    let error =
        crate::prototype::native_pointer(&mut app, pixel, super::BRUSH_WINDOW, super::BRUSH_WINDOW)
            .unwrap_err();
    assert!(error.starts_with("No granted prototype matches"), "{error}");
    assert!(!app.tools.stroking());
}

#[test]
fn escape_abandons_the_stroke_and_the_frame_records_its_preview() {
    let (_temporary, mut app) = erasing_application(|_| {});
    acknowledge_ui(&mut app);
    drag(&mut app, [0, 3], &[]);
    let record = app.area_erase_frame().unwrap();
    assert_eq!(
        record,
        json!({"cells": 1, "protos": null, "removes": 1, "by_proto": {"gate": 1},
            "ungranted": 0, "first": [[0, 3]]})
    );
    route(&mut app, &super::zones::key(Keycode::Escape)).unwrap();
    assert!(!app.tools.stroking());
    assert!(app.area_erase_frame().is_none());
    assert_eq!(app.session.applied_steps().len(), 0);
    assert!(uids(&app).contains("gate_west"));
}

#[test]
fn a_view_only_window_refuses_the_press_in_its_words() {
    let (_temporary, mut app) = erasing_application(|_| {});
    // Four windows to the right: outside the edit area, the catalog's view.
    for _ in 0..4 {
        route(&mut app, &super::zones::key(Keycode::D)).unwrap();
    }
    assert!(!app.session.catalog().editable());
    acknowledge_ui(&mut app);
    let pixel = super::cell_pixel(&mut app, 9, 1);
    let error =
        crate::prototype::native_pointer(&mut app, pixel, super::BRUSH_WINDOW, super::BRUSH_WINDOW)
            .unwrap_err();
    assert_eq!(error, tilewright_editor_ui::VIEW_ONLY);
    assert!(!app.tools.stroking());
    assert_eq!(app.session.applied_steps().len(), 0);
}

#[test]
fn a_capped_stroke_says_so_in_the_status_line_and_the_frame_record() {
    let (_temporary, mut app) = erasing_application(|_| {});
    acknowledge_ui(&mut app);
    drag(&mut app, [0, 3], &[]);
    // A drawn view holds at most as many tiles as the cap, so the cap is
    // set as a stamp past it would set it; later samples add nothing.
    app.tools.area_erase_mut().unwrap().cap();
    drag_on(&mut app, &[[1, 4]]);
    assert_eq!(
        app.status_label(),
        "Erasing objects on 1 tile: 1 object to remove (1 gate); release to apply. Brush limit reached."
    );
    assert_eq!(app.area_erase_frame().unwrap()["capped"], true);
    // A refused line ends its sentence before the limit's.
    route(&mut app, &super::zones::key(Keycode::Escape)).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [5, 5], &[]);
    app.tools.area_erase_mut().unwrap().cap();
    assert_eq!(
        app.status_label(),
        "Erasing objects on 1 tile refused: object removal changes nothing: the covered tiles hold no object to remove. Brush limit reached."
    );
    assert_eq!(app.area_erase_frame().unwrap()["capped"], true);
    // The capped stroke still records the cells it has.
    release(&mut app, [5, 5]).unwrap_err();
    acknowledge_ui(&mut app);
    drag(&mut app, [0, 3], &[]);
    app.tools.area_erase_mut().unwrap().cap();
    release(&mut app, [0, 3]).unwrap();
    assert!(matches!(
        accepted(&app),
        Action::RemoveObjects { ref cells, .. } if cells == &[[0, 3]]
    ));
}

#[test]
fn without_cell_slots_the_running_line_says_the_preview_is_unavailable() {
    let (_temporary, mut app) = erasing_application(|_| {});
    acknowledge_ui(&mut app);
    drag(&mut app, [0, 3], &[]);
    assert!(app.prepared.withhold_cell_slots());
    assert_eq!(
        app.status_label(),
        "Erasing objects on 1 tile: 1 object to remove (1 gate); release to apply. Preview unavailable for this view."
    );
}

#[test]
fn choosing_or_leaving_the_row_never_moves_a_row_under_the_pointer() {
    let (_temporary, mut app) = place_application(|_| {});
    let bounds = |app: &mut Application, control: &Control| {
        app.refresh_ui();
        app.ui
            .widgets
            .iter()
            .find(|widget| widget.control.as_ref() == Some(control))
            .map(|widget| widget.bounds)
    };
    let erase = Control::EraseObjects;
    let bush = Control::PlacePalette("bush".into());
    let (erase_before, bush_before) = (bounds(&mut app, &erase), bounds(&mut app, &bush));
    assert!(erase_before.is_some() && bush_before.is_some());
    press_widget(&mut app, &erase).unwrap();
    assert!(app.tools.erasing_objects());
    assert_eq!(bounds(&mut app, &erase), erase_before);
    assert_eq!(bounds(&mut app, &bush), bush_before);
    // The brush rows follow the palette.
    let texts: Vec<String> = rows(&app).into_iter().map(|row| row.0).collect();
    let brush_row = texts
        .iter()
        .position(|text| text.starts_with("Brush:"))
        .unwrap();
    let stone = texts
        .iter()
        .position(|text| text == "stone / item")
        .unwrap();
    assert!(brush_row > stone, "{texts:?}");
    // A quick second press on the same spot hits the same row.
    press_widget(&mut app, &erase).unwrap();
    assert!(app.tools.erasing_objects());
    press_widget(&mut app, &bush).unwrap();
    assert!(!app.tools.erasing_objects());
    assert_eq!(bounds(&mut app, &erase), erase_before);
    assert_eq!(bounds(&mut app, &bush), bush_before);
}

#[test]
fn the_favourites_keep_their_rows_while_erasing() {
    let (temporary, mut app) = place_application(|_| {});
    let file = format!(
        r#"{{"format": "{}", "objects": ["lamp", "bush"]}}"#,
        tilewright_editor_ui::favourites::FORMAT
    );
    let directory = super::favourites::palettes_directory(temporary.path(), file.as_bytes());
    app.favourites = Some(
        crate::prototype::favourites_view::Personal::open(tilewright_source::SourceRoot::new(
            &directory,
        ))
        .unwrap(),
    );
    // Bush, chosen on entry, is the second favourite: Move up is laid out.
    assert_eq!(app.tools.placement_choice(), Some("bush"));
    let row = |app: &mut Application, control: &Control| {
        app.refresh_ui();
        app.ui
            .widgets
            .iter()
            .find(|widget| widget.control.as_ref() == Some(control))
            .map(|widget| (widget.bounds, widget.enabled))
    };
    let (erase_before, _) = row(&mut app, &Control::EraseObjects).unwrap();
    assert_eq!(
        row(&mut app, &Control::FavouriteRaise).map(|r| r.1),
        Some(true)
    );
    press_widget(&mut app, &Control::EraseObjects).unwrap();
    assert!(app.tools.erasing_objects());
    assert_eq!(
        row(&mut app, &Control::EraseObjects).unwrap().0,
        erase_before
    );
    // Still laid out, disabled: nothing to move while erasing.
    assert_eq!(
        row(&mut app, &Control::FavouriteRaise).map(|r| r.1),
        Some(false)
    );
    assert_eq!(
        row(&mut app, &Control::FavouriteStar).map(|r| r.1),
        Some(false)
    );
}
