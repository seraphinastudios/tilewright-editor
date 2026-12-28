// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Picking within a stack (ADR 0024): the sidebar's list of everything
//! drawn under a click, stepping down by clicking again, and the selection's
//! outline over what covers it, through real pointer events on the CPU
//! scene path. The world is a temporary copy of the MIT neutral sample with
//! a pile on tile (5, 3): two crates and a bush on a higher sub-layer, and
//! on the tile in front a lamp whose top reaches over them.
#![allow(clippy::float_cmp)] // The same pixel, worked out twice.
use super::fixtures::edit_json;
use super::{BRUSH_WINDOW, acknowledge_ui, cell_pixel, delete_application, widget_point};
use crate::prototype::Application;
use crate::prototype::stack_view::{LISTED, SAME_SPOT, foot, heading};
use crate::workspace_render::{OUTLINE_DARK, OUTLINE_LIGHT, OUTLINE_RESOURCES, outline_bands};
use crate::workspace_ui::{Control, WorkspaceUi};
use serde_json::{Value, json};
use std::path::Path;
use tilewright_editor_preview::{SelectionKey, Silhouette};
use tilewright_editor_ui::Action;

const CHUNK: &str = "planes/main/layers/0/0_0.jsonc";

fn placed(uid: &str, proto: &str, at: [i64; 2], sub_layer: i64) -> Value {
    json!({"uid": uid, "at": at, "proto": proto, "layer": "item", "sub_layer": sub_layer})
}

fn add(root: &Path, objects: Vec<Value>) {
    edit_json(root, CHUNK, |chunk| {
        chunk["objects"].as_array_mut().unwrap().extend(objects);
    });
}

pub(super) fn pile(root: &Path) {
    add(
        root,
        vec![
            placed("crate_a", "crate", [5, 3], 0),
            placed("crate_b", "crate", [5, 3], 0),
            placed("bush_1", "bush", [5, 3], 1),
            placed("lamp_1", "lamp", [5, 4], 0),
        ],
    );
}

pub(super) fn object(uid: &str) -> SelectionKey {
    SelectionKey::Object { uid: uid.into() }
}

/// The uid of the selection, or `ground` for a cell.
pub(super) fn selected(app: &Application) -> &str {
    match app.session.selection() {
        Some(SelectionKey::Object { uid }) => uid,
        Some(SelectionKey::Cell { .. }) => "ground",
        None => "nothing",
    }
}

pub(super) fn press(app: &mut Application, point: [f32; 2]) -> Result<(), String> {
    acknowledge_ui(app);
    let result = crate::prototype::native_pointer(app, point, BRUSH_WINDOW, BRUSH_WINDOW);
    app.refresh_ui();
    result
}

/// The bottom middle of tile (5, 3), where the pile and the lamp overlap.
pub(super) fn pile_pixel(app: &mut Application) -> [f32; 2] {
    let corner = cell_pixel(app, 5, 3);
    [corner[0] + 16.0, corner[1] + 28.0]
}

/// The list as laid out: its first line, each row's words, whether it is
/// the selection, and its line under the rows.
fn list(app: &Application) -> (Option<String>, Vec<(String, bool)>) {
    let rows = app
        .ui
        .widgets
        .iter()
        .filter(|widget| matches!(widget.control, Some(Control::StackEntry(_))))
        .map(|widget| (widget.text.clone(), widget.active))
        .collect();
    let head = app
        .ui
        .widgets
        .iter()
        .find(|widget| widget.text.starts_with("Under the click"))
        .map(|widget| widget.text.clone());
    (head, rows)
}

/// The entries the list holds, by uid, front to back.
pub(super) fn listed(app: &Application) -> Vec<String> {
    app.listed_stack().map_or_else(Vec::new, |stack| {
        stack
            .keys
            .iter()
            .map(|key| match key {
                SelectionKey::Object { uid } => uid.clone(),
                SelectionKey::Cell { grid, .. } => grid.clone(),
            })
            .collect()
    })
}

#[test]
fn a_click_lists_everything_under_it_and_a_row_selects_what_it_names() {
    let (_temporary, mut app) = delete_application(pile);
    assert_eq!(list(&app), (None, Vec::new()));
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    assert_eq!(selected(&app), "lamp_1");
    assert_eq!(
        listed(&app)[..4],
        ["lamp_1", "bush_1", "crate_b", "crate_a"]
    );
    let total = listed(&app).len();
    assert_eq!(listed(&app).last().unwrap(), "floor");
    let (head, rows) = list(&app);
    assert_eq!(head.unwrap(), heading(Some(0), total));
    assert_eq!(
        rows[..4],
        [
            ("lamp 5,4 / item 0".to_owned(), true),
            ("bush 5,3 / item 1".to_owned(), false),
            ("crate 5,3 / item 0".to_owned(), false),
            ("crate 5,3 / item 0".to_owned(), false),
        ]
    );
    // Every row shows its art, and the list tops the sidebar.
    let first = app
        .ui
        .widgets
        .iter()
        .position(|widget| widget.text.starts_with("Under the click"))
        .unwrap();
    assert_eq!(app.ui.widgets[first].layout.y, 56);
    assert!(app.ui.widgets[first + 1].thumbnail.is_some());

    // A covered object, by its row; the list stays where it was.
    let before = list(&app).1.len();
    let row = widget_point(&mut app, &Control::StackEntry(object("crate_a")));
    press(&mut app, row).unwrap();
    assert_eq!(selected(&app), "crate_a");
    let (head, rows) = list(&app);
    assert_eq!(head.unwrap(), heading(Some(3), total));
    assert_eq!(rows.len(), before);
    assert_eq!(rows.iter().position(|row| row.1), Some(3));
    assert_eq!(
        widget_point(&mut app, &Control::StackEntry(object("crate_a"))),
        row
    );
    // Clearing the selection keeps the list, with nothing marked.
    app.control(Control::Clear).unwrap();
    app.refresh_ui();
    assert_eq!(list(&app).0.unwrap(), heading(None, total));
    // Nothing was written.
    assert_eq!(app.session.history().depths(), (0, 0));
}

#[test]
fn bare_ground_selects_as_a_pick_does_and_lists_nothing() {
    let (_temporary, mut app) = delete_application(pile);
    let corner = cell_pixel(&mut app, 6, 2);
    let point = [corner[0] + 16.0, corner[1] + 16.0];
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let picked = app
        .prepared
        .pick(
            app.view.frame_revision,
            point[0] as u32,
            point[1] as u32,
            false,
        )
        .unwrap();
    press(&mut app, point).unwrap();
    assert_eq!(app.session.selection().cloned(), picked);
    assert!(matches!(picked, Some(SelectionKey::Cell { .. })));
    assert_eq!(list(&app), (None, Vec::new()));
    // Clicking it again changes nothing.
    press(&mut app, point).unwrap();
    assert_eq!(app.session.selection().cloned(), picked);
    // Off the map's art: refused as before, and the list goes.
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    assert!(!listed(&app).is_empty());
    assert_eq!(
        press(&mut app, [3.0, 60.0]).unwrap_err(),
        "no selectable semantic hit at this pixel"
    );
    assert!(listed(&app).is_empty());
}

#[test]
fn clicking_the_same_spot_steps_down_and_wraps() {
    let (_temporary, mut app) = delete_application(pile);
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    let entries = listed(&app).len();
    let mut met = vec![app.session.selection().cloned().unwrap()];
    // A few pixels of wobble are the same spot, measured from the first
    // click, so a run cannot drift.
    let wobble = [[2.0, 0.0], [-2.0, 1.0], [0.0, -2.0], [1.0, 1.0]];
    for step in 1..entries {
        let [dx, dy] = wobble[step % wobble.len()];
        press(&mut app, [point[0] + dx, point[1] + dy]).unwrap();
        met.push(app.session.selection().cloned().unwrap());
    }
    assert_eq!(met, app.listed_stack().unwrap().keys);
    press(&mut app, point).unwrap();
    assert_eq!(selected(&app), "lamp_1", "after the last, the first");
    // It goes on from a row chosen in the list.
    app.control(Control::StackEntry(object("crate_b"))).unwrap();
    press(&mut app, point).unwrap();
    assert_eq!(selected(&app), "crate_a");
    // After the selection was cleared it starts at the top.
    app.control(Control::Clear).unwrap();
    press(&mut app, point).unwrap();
    assert_eq!(selected(&app), "lamp_1");
}

#[test]
fn a_click_elsewhere_never_steps() {
    let (_temporary, mut app) = delete_application(pile);
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    // The same stack, but further than the tolerance: a new spot's top.
    #[allow(clippy::cast_precision_loss)]
    let far = [point[0] - (SAME_SPOT + 1) as f32, point[1]];
    let before = listed(&app);
    press(&mut app, far).unwrap();
    assert_eq!(listed(&app), before);
    assert_eq!(selected(&app), "lamp_1");
    // Within it, but another stack: a pixel above the lamp's top.
    let corner = cell_pixel(&mut app, 5, 3);
    let edge = [corner[0] + 16.0, corner[1] + 25.0];
    press(&mut app, edge).unwrap();
    assert_eq!(selected(&app), "lamp_1");
    press(&mut app, [edge[0], edge[1] - 3.0]).unwrap();
    assert_eq!(selected(&app), "bush_1");
    assert!(!listed(&app).contains(&"lamp_1".to_owned()));
    // Move mode lists, and never steps.
    app.control(Control::Move).unwrap();
    for _ in 0..3 {
        press(&mut app, point).unwrap();
        assert_eq!(selected(&app), "lamp_1");
        assert!(listed(&app).len() > 4);
    }
    // Other modes do not show it; a click that selects a tile drops it.
    app.control(Control::Terrain).unwrap();
    app.refresh_ui();
    assert_eq!(list(&app), (None, Vec::new()));
    assert!(app.control(Control::StackEntry(object("bush_1"))).is_err());
    app.control(Control::Anchor).unwrap();
    press(&mut app, point).unwrap();
    app.control(Control::Select).unwrap();
    assert!(listed(&app).is_empty());
}

#[test]
fn a_view_that_zooms_or_resizes_drops_the_list() {
    let (_temporary, mut app) = delete_application(pile);
    let point = pile_pixel(&mut app);
    let step = |app: &mut Application| {
        press(app, point).unwrap();
        press(app, point).unwrap();
        assert_eq!(selected(app), "bush_1");
        assert!(!listed(app).is_empty());
    };
    step(&mut app);
    app.change_view(|camera| camera.zoom = 2.0, "refused")
        .unwrap();
    assert!(listed(&app).is_empty());
    app.change_view(|camera| camera.zoom = 1.0, "refused")
        .unwrap();
    // Back at the same view it starts at the top.
    step(&mut app);
    app.view.camera.width -= 10;
    app.reflow().unwrap();
    assert!(listed(&app).is_empty());
}

#[test]
fn a_view_that_turns_drops_the_list() {
    let (_temporary, mut app) = delete_application(|root| {
        pile(root);
        edit_json(root, "profile/profile.jsonc", |profile| {
            profile["projection"] =
                json!({"kind": "isometric", "tile_width": 64, "tile_height": 32});
        });
    });
    let quads = app.prepared.quads_of(&object("crate_b"));
    let [left, top] = quads[0].positions[0];
    let point = [left + 12.0, top + 12.0];
    press(&mut app, point).unwrap();
    assert!(!listed(&app).is_empty());
    // Only the turn differs: the camera and the bounds stay.
    for turn in [1, 0] {
        app.view.rotation = turn;
        app.rebuild().unwrap();
        assert!(listed(&app).is_empty(), "turn {turn}");
        press(&mut app, point).ok();
    }
}

/// `app` in a window of [`BRUSH_WINDOW`]'s logical size whose pixels are
/// `scale` times as fine, with the art drawn `zoom` times.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn scaled(app: &mut Application, scale: f32, zoom: f32) -> (u32, u32) {
    let physical = (
        (1280.0 * scale).round() as u32,
        (800.0 * scale).round() as u32,
    );
    app.ui = WorkspaceUi::new(BRUSH_WINDOW, physical);
    app.view.camera.width = physical.0;
    app.view.camera.height = physical.1;
    app.view.camera.zoom = zoom;
    app.rebuild().unwrap();
    app.refresh_ui();
    physical
}

#[test]
fn the_same_spot_is_measured_in_logical_pixels() {
    let (_temporary, mut app) = delete_application(pile);
    let physical = scaled(&mut app, 2.0, 2.0);
    let corner = cell_pixel(&mut app, 5, 3);
    // In logical pixels, where the pile and the lamp overlap.
    let point = [corner[0] / 2.0 + 16.0, corner[1] / 2.0 + 28.0];
    let click = |app: &mut Application, aside: f32| {
        acknowledge_ui(app);
        crate::prototype::native_pointer(app, [point[0] - aside, point[1]], BRUSH_WINDOW, physical)
            .unwrap();
        app.refresh_ui();
    };
    click(&mut app, 0.0);
    assert_eq!(selected(&app), "lamp_1");
    let stack = listed(&app);
    // Three logical pixels are six physical ones.
    click(&mut app, 3.0);
    assert_eq!(listed(&app), stack);
    assert_eq!(selected(&app), "bush_1");
    click(&mut app, 5.0);
    assert_eq!(listed(&app), stack);
    assert_eq!(selected(&app), "lamp_1");
}

#[test]
fn the_outline_is_a_whole_number_of_pixels_nearest_the_display_scale() {
    let (_temporary, mut app) = delete_application(pile);
    app.action(Action::Select {
        generation: app.view.frame_revision,
        key: object("crate_a"),
    })
    .unwrap();
    for (scale, unit) in [
        (0.5, 1),
        (1.0, 1),
        (1.25, 1),
        (1.5, 2),
        (1.75, 2),
        (2.0, 2),
        (3.0, 3),
    ] {
        scaled(&mut app, scale, 1.0);
        let quads = app.prepared.quads_of(&object("crate_a"));
        let art = app.prepared.silhouette(&quads).unwrap().unwrap();
        let (_, textures) = app.selection_outline().unwrap();
        let [(texture, _)] = textures.values().collect::<Vec<_>>()[..] else {
            panic!("one band");
        };
        assert_eq!(texture.width, art.width + 6 * unit, "scale {scale}");
        assert_eq!(texture.height, art.height + 6 * unit, "scale {scale}");
    }
}

#[test]
fn a_run_begins_in_select_mode() {
    let (_temporary, mut app) = delete_application(pile);
    let point = pile_pixel(&mut app);
    app.control(Control::Move).unwrap();
    press(&mut app, point).unwrap();
    assert_eq!(selected(&app), "lamp_1");
    // The first click in Select mode is the run's first, not its second.
    app.control(Control::Select).unwrap();
    press(&mut app, point).unwrap();
    assert_eq!(selected(&app), "lamp_1");
    press(&mut app, point).unwrap();
    assert_eq!(selected(&app), "bush_1");
    // Nor does a row chosen in Move mode begin one.
    app.control(Control::Move).unwrap();
    app.control(Control::StackEntry(object("crate_b"))).unwrap();
    app.control(Control::Select).unwrap();
    press(&mut app, point).unwrap();
    assert_eq!(selected(&app), "lamp_1");
}

#[test]
fn a_refused_resize_pauses_editing_with_an_object_selected() {
    // 460 crates drawn 96 pixels wide on one tile fill a narrow window's
    // raster budget; a wider one exceeds it. One more stands low down.
    let (_temporary, mut app) = delete_application(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            for entry in catalog["prototypes"].as_array_mut().unwrap() {
                if entry["proto"] == "crate" {
                    entry["scale"] = 4.into();
                }
            }
        });
        add(
            root,
            (0..460)
                .map(|n| placed(&format!("crate_{n:03}"), "crate", [4, 3], 0))
                .chain([placed("stone_low", "stone", [4, 4], 0)])
                .collect(),
        );
    });
    let resize = |app: &mut Application, size: (u32, u32)| {
        app.ui = WorkspaceUi::new(size, size);
        app.view.camera.width = size.0;
        app.view.camera.height = size.1;
        app.reflow()
    };
    app.view.camera.zoom = 8.0;
    app.view.camera.center = [4.5, 2.5];
    resize(&mut app, (720, 1400)).unwrap();
    app.action(Action::Select {
        generation: app.view.frame_revision,
        key: object("stone_low"),
    })
    .unwrap();
    app.refresh_ui();
    app.workspace_frame().unwrap();
    let quads = app.prepared.quads_of(&object("stone_low"));
    let art = app.prepared.silhouette(&quads).unwrap().unwrap();
    assert!(art.top > 810, "below the smaller window: {}", art.top);
    // The scene shown stays the old one, so the frame is refused by name.
    resize(&mut app, (1200, 800)).unwrap_err();
    app.refresh_ui();
    let error = crate::prototype::workspace_presentation(&mut app)
        .err()
        .unwrap();
    assert!(error.contains("TargetMismatch"), "{error}");
    // A window it can draw again shows the outline again.
    resize(&mut app, (720, 1400)).unwrap();
    app.refresh_ui();
    app.workspace_frame().unwrap();
}

#[test]
fn a_full_frame_leaves_out_the_outline_first_and_alone() {
    let (_temporary, mut app) = delete_application(pile);
    app.control(Control::Anchor).unwrap();
    app.refresh_ui();
    app.action(Action::Select {
        generation: app.view.frame_revision,
        key: object("crate_a"),
    })
    .unwrap();
    app.refresh_ui();
    let quads = |app: &mut Application| -> Vec<tilewright_scene::Quad> {
        crate::prototype::workspace_presentation(app)
            .unwrap()
            .scene
            .quads()
            .to_vec()
    };
    let outlines = |quads: &[tilewright_scene::Quad]| {
        quads
            .iter()
            .filter(|quad| OUTLINE_RESOURCES.contains(&quad.resource_id.0))
            .count()
    };
    let whole = quads(&mut app);
    assert_eq!(outlines(&whole), 1);
    let badges = crate::prototype::badge_overlay(&app);
    assert!(!badges.is_empty());
    // The outline is drawn before, so under, every badge.
    let outline = whole
        .iter()
        .position(|quad| OUTLINE_RESOURCES.contains(&quad.resource_id.0));
    let first_badge = whole.iter().position(|quad| {
        badges
            .iter()
            .any(|badge| (badge.resource_id, badge.positions) == (quad.resource_id, quad.positions))
    });
    assert!(outline.unwrap() < first_badge.unwrap());
    let status = app.status_label();
    app.frame_limits.maximum_quads = whole.len() - 1;
    let without = quads(&mut app);
    assert_eq!(outlines(&without), 0);
    assert_eq!(without.len(), whole.len() - 1, "everything else is kept");
    assert!(!app.preview_omitted);
    assert_eq!(app.status_label(), status);
    // One less, and the badges go too, which the status line says.
    app.frame_limits.maximum_quads = whole.len() - 2;
    assert!(quads(&mut app).len() < without.len());
    assert!(app.preview_omitted);
}

#[test]
fn an_edit_an_undo_or_a_hidden_layer_brings_the_list_up_to_date() {
    let (_temporary, mut app) = delete_application(pile);
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    let whole = listed(&app);
    // Deleting the front object: gone from the list, and its row is
    // refused if it is pressed all the same.
    app.control(Control::Delete).unwrap();
    assert!(app.session.world().object("lamp_1").is_none());
    assert_eq!(listed(&app), whole[1..]);
    let error = app
        .control(Control::StackEntry(object("lamp_1")))
        .unwrap_err();
    assert_eq!(
        error,
        "That is no longer drawn at the clicked spot; click the map again."
    );
    assert_eq!(selected(&app), "nothing");
    // Its undo brings it back, and the next click starts at the top.
    app.control(Control::StackEntry(object("bush_1"))).unwrap();
    app.action(Action::Undo).unwrap();
    assert_eq!(listed(&app), whole);
    assert_eq!(selected(&app), "bush_1");
    press(&mut app, point).unwrap();
    assert_eq!(selected(&app), "lamp_1");
    // An edit elsewhere changes nothing here: the click steps on.
    app.session
        .set_uid_source(Box::new(tilewright_editor_ui::uid::SeededUidSource::new(7)));
    app.action(Action::Place {
        plane: "main".into(),
        layer: 0,
        x: 1,
        y: 1,
        proto: "stone".into(),
        facing: None,
        look: None,
        expected: super::fixtures::revision(&app.session),
    })
    .unwrap();
    app.control(Control::StackEntry(object("bush_1"))).unwrap();
    press(&mut app, point).unwrap();
    assert_eq!(selected(&app), "crate_b");
    // A hidden layer leaves only the ground, so no list; shown, it is back.
    app.control(Control::LayerVisibility("item".into()))
        .unwrap();
    assert!(!listed(&app).iter().any(|uid| whole[..4].contains(uid)));
    app.control(Control::LayerVisibility("item".into()))
        .unwrap();
    assert_eq!(listed(&app), whole);
    // While drawing is blocked no list is offered.
    app.blocked = Some(crate::prototype::Blocked::new(
        crate::prototype::BlockCause::Sources,
        "test",
    ));
    app.refresh_ui();
    assert_eq!(list(&app), (None, Vec::new()));
}

#[test]
fn a_frame_change_that_changes_the_stack_starts_at_the_top() {
    let (_temporary, mut app) = delete_application(|root| {
        pile(root);
        // The bush turns into the lower stone, then back.
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["format"] = "tilewright.editor-preview/2".into();
            for entry in catalog["prototypes"].as_array_mut().unwrap() {
                if entry["proto"] == "lamp" {
                    entry["animation"] =
                        json!({"frames": ["lamp", "stone"], "millis": 100, "sync": true});
                }
            }
        });
    });
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    press(&mut app, point).unwrap();
    assert_eq!(selected(&app), "bush_1");
    app.control(Control::AnimationStep).unwrap();
    assert_eq!(app.prepared.clock_millis(), 100);
    // The rows stay under the pointer until the next click.
    assert_eq!(listed(&app)[0], "lamp_1");
    press(&mut app, point).unwrap();
    assert_eq!(selected(&app), "bush_1", "the top of the new stack");
    assert_eq!(listed(&app)[0], "bush_1");
    press(&mut app, point).unwrap();
    assert_eq!(selected(&app), "crate_b");
}

#[test]
fn a_long_list_is_capped_scrolls_and_leaves_room_for_the_inspector() {
    let (_temporary, mut app) = delete_application(|root| {
        add(
            root,
            (0..80)
                .map(|n| placed(&format!("crate_{n:02}"), "crate", [5, 3], 0))
                .collect(),
        );
    });
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    let stack = app.listed_stack().unwrap().clone();
    assert_eq!(stack.keys.len(), LISTED);
    assert!(stack.total > 80);
    let (head, rows) = list(&app);
    assert_eq!(head.unwrap(), heading(Some(0), stack.total));
    assert_eq!(rows.len(), 6);
    let under = |app: &Application, from: usize, shown: usize| {
        let text = foot(from, shown, LISTED, stack.total).unwrap();
        assert!(app.ui.widgets.iter().any(|w| w.text == text), "{text}");
    };
    under(&app, 0, 6);
    // The wheel over the list scrolls it alone, and stops at its ends.
    let row = widget_point(&mut app, &Control::StackEntry(stack.keys[2].clone()));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (x, y) = (row[0] as u32, row[1] as u32);
    let before = app.scrolls();
    app.wheel(x, y, -3);
    assert_ne!(app.scrolls(), before);
    app.refresh_ui();
    under(&app, 3, 6);
    assert_eq!(app.sidebar_scroll, 0);
    app.wheel(x, y, -32);
    app.wheel(x, y, -32);
    app.refresh_ui();
    under(&app, LISTED - 6, 6);
    app.wheel(x, 780, -1);
    assert_eq!(app.sidebar_scroll, 1);
    // Stepping scrolls to the selected row, and wraps after the last
    // listed one.
    press(&mut app, point).unwrap();
    assert_eq!(app.session.selection(), Some(&stack.keys[1]));
    assert!(list(&app).1.iter().any(|row| row.1));
    app.control(Control::StackEntry(stack.keys[LISTED - 1].clone()))
        .unwrap();
    press(&mut app, point).unwrap();
    assert_eq!(app.session.selection(), Some(&stack.keys[0]));
    assert!(list(&app).1[0].1);

    // Laid out whole, without overlaps, at every window size, with rows of
    // the inspector under it.
    for size in [(1280, 800), (720, 480), (1920, 1080)] {
        app.ui = WorkspaceUi::new(size, size);
        app.refresh_ui();
        let sidebar: Vec<_> = app
            .ui
            .widgets
            .iter()
            .filter(|widget| widget.layout.x >= app.ui.sidebar_x() && widget.layout.y >= 48)
            .collect();
        for pair in sidebar.windows(2) {
            assert!(
                pair[0].layout.y + pair[0].layout.height <= pair[1].layout.y,
                "{size:?}: {} / {}",
                pair[0].text,
                pair[1].text
            );
        }
        let last = sidebar
            .iter()
            .rposition(|widget| matches!(widget.control, Some(Control::StackEntry(_))))
            .unwrap();
        let rows = list(&app).1.len();
        assert!((2..=6).contains(&rows), "{size:?}: {rows}");
        assert!(sidebar.len() - last > 5, "{size:?}: inspector rows");
    }
}

/// The composed workspace's pixel at `x, y`.
fn pixel(frame: &tilewright_render_api::FrameOutput, x: u32, y: u32) -> [u8; 4] {
    let at = (y as usize * frame.width as usize + x as usize) * 4;
    frame.rgba8[at..at + 4].try_into().unwrap()
}

#[test]
fn a_covered_selections_outline_draws_over_what_covers_it_and_changes_no_art() {
    let (_temporary, mut app) = delete_application(pile);
    app.refresh_ui();
    let plain = app.workspace_frame().unwrap();
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    app.control(Control::StackEntry(object("crate_a"))).unwrap();
    app.refresh_ui();
    let outlined = app.workspace_frame().unwrap();
    let mask = app.prepared.mask(app.view.frame_revision, false).unwrap();
    let quads = app.prepared.quads_of(&object("crate_a"));
    let art = app.prepared.silhouette(&quads).unwrap().unwrap();
    let (mut over, mut dark) = (0, 0);
    for y in art.top - 3..art.top + art.height + 3 {
        for x in art.left - 3..art.left + art.width + 3 {
            let inside = (art.left..art.left + art.width).contains(&x)
                && (art.top..art.top + art.height).contains(&y)
                && art.covered[((y - art.top) * art.width + x - art.left) as usize];
            let now = pixel(&outlined, x, y);
            if inside {
                // Whatever is drawn over the crate stays as it was.
                assert_eq!(now, pixel(&plain, x, y), "{x}, {y}");
                continue;
            }
            assert!([OUTLINE_LIGHT, OUTLINE_DARK].contains(&now), "{x}, {y}");
            dark += usize::from(now == OUTLINE_DARK);
            let cover = mask.pick(x, y).unwrap();
            over += usize::from([Some(object("bush_1")), Some(object("lamp_1"))].contains(&cover));
        }
    }
    assert!(over > 0, "the outline crosses what covers the crate");
    assert!(dark > 0);
    // The picks are the World's: the outline is never one.
    assert_eq!(
        app.prepared
            .pick(app.view.frame_revision, art.left + 12, art.top + 23, false)
            .unwrap(),
        Some(object("lamp_1"))
    );
    // It shows in the other modes too, and goes with the selection.
    let drawn = |app: &mut Application| {
        crate::prototype::workspace_presentation(app)
            .unwrap()
            .scene
            .quads()
            .iter()
            .filter(|quad| OUTLINE_RESOURCES.contains(&quad.resource_id.0))
            .inspect(|quad| assert!(!quad.pickable))
            .count()
    };
    assert_eq!(drawn(&mut app), 1);
    app.control(Control::Move).unwrap();
    assert_eq!(drawn(&mut app), 1);
    app.control(Control::Clear).unwrap();
    assert_eq!(drawn(&mut app), 0);
    // A ground cell's shows in Select mode only.
    app.control(Control::Select).unwrap();
    let corner = cell_pixel(&mut app, 6, 2);
    press(&mut app, [corner[0] + 16.0, corner[1] + 16.0]).unwrap();
    assert_eq!(drawn(&mut app), 1);
    app.control(Control::Terrain).unwrap();
    assert_eq!(drawn(&mut app), 0);
}

#[test]
fn an_outline_is_kept_until_what_it_outlines_changes() {
    let (_temporary, mut app) = delete_application(pile);
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    let revision = |app: &mut Application| {
        let (quads, art) = app.selection_outline().unwrap();
        assert_eq!(quads.len(), art.len());
        quads[0].resource_revision
    };
    let first = revision(&mut app);
    // A selection already drawn, prepared again, keeps its texture.
    app.control(Control::StackEntry(object("lamp_1"))).unwrap();
    assert_eq!(revision(&mut app), first);
    app.control(Control::StackEntry(object("bush_1"))).unwrap();
    assert!(revision(&mut app) > first);
}

#[test]
fn outline_rings_hug_the_art_stay_in_the_viewport_and_split_into_bands() {
    // One pixel of art at (1, 5) of an 8 x 12 viewport.
    let dot = Silhouette {
        left: 1,
        top: 5,
        width: 1,
        height: 1,
        covered: vec![true],
    };
    let bands = outline_bands(&dot, (8, 12), 1);
    let [band] = bands.as_slice() else {
        panic!("one band");
    };
    assert_eq!((band.left, band.top, band.width, band.height), (0, 2, 5, 7));
    let rows: Vec<String> = band.bytes[12..]
        .chunks(4 * 5)
        .map(|row| {
            row.chunks(4)
                .map(|pixel| match <[u8; 4]>::try_from(pixel).unwrap() {
                    OUTLINE_LIGHT => '+',
                    OUTLINE_DARK => '#',
                    [0, 0, 0, 0] => '.',
                    other => panic!("{other:?}"),
                })
                .collect()
        })
        .collect();
    assert_eq!(
        rows,
        [
            "#####", "++++#", "++++#", "+.++#", "++++#", "++++#", "#####"
        ]
    );
    // Art that fills a large viewport: the rings lie outside it.
    let (width, height) = (3840, 2160);
    let full = |covered: bool| Silhouette {
        left: 0,
        top: 0,
        width,
        height,
        covered: vec![covered; (width * height) as usize],
    };
    assert!(outline_bands(&full(true), (width, height), 1).is_empty());
    // With a hole at each end, only the bands with a ring are made.
    let mut holes = full(true);
    holes.covered[0] = false;
    *holes.covered.last_mut().unwrap() = false;
    let bands = outline_bands(&holes, (width, height), 1);
    assert_eq!(bands.len(), 2);
    assert_eq!(bands[0].top, 0);
    assert_eq!(bands[1].top + bands[1].height, height);
    assert!(bands.iter().all(|band| band.bytes.len() < 5 << 20));
}

/// A picture of an outline around `art` (`x` is covered): `+` light, `#`
/// dark, `x` the art, `.` clear.
fn drawn_outline(art: &[&str], unit: u32) -> Vec<String> {
    let (width, height) = (art[0].len(), art.len());
    let covered = art.iter().flat_map(|row| row.bytes().map(|b| b == b'x'));
    let silhouette = Silhouette {
        left: 0,
        top: 0,
        width: u32::try_from(width).unwrap(),
        height: u32::try_from(height).unwrap(),
        covered: covered.collect(),
    };
    let size = (silhouette.width, silhouette.height);
    let mut rows: Vec<Vec<u8>> = art.iter().map(|row| row.as_bytes().to_vec()).collect();
    for band in outline_bands(&silhouette, size, unit) {
        for (index, pixel) in band.bytes[12..].chunks(4).enumerate() {
            let x = band.left as usize + index % band.width as usize;
            let y = band.top as usize + index / band.width as usize;
            let mark = match <[u8; 4]>::try_from(pixel).unwrap() {
                OUTLINE_LIGHT => b'+',
                OUTLINE_DARK => b'#',
                _ => continue,
            };
            assert_ne!(rows[y][x], b'x', "the art is never drawn on");
            rows[y][x] = mark;
        }
    }
    rows.into_iter()
        .map(|row| String::from_utf8(row).unwrap())
        .collect()
}

#[test]
fn gaps_narrower_than_the_rings_stay_clear() {
    // Two pickets four apart, then a gap the rings fit into on both sides.
    let art = [
        "..............................",
        "..............................",
        "..............................",
        "..............................",
        "....x....x........x...........",
        "....x....x........x...........",
        "....x....x........x...........",
        "..............................",
        "..............................",
        "..............................",
        "..............................",
    ];
    assert_eq!(
        drawn_outline(&art, 1),
        [
            "..............................",
            ".############..#######........",
            ".#++++++++++#..#+++++#........",
            ".#++++++++++#..#+++++#........",
            ".#++x....x++#..#++x++#........",
            ".#++x....x++#..#++x++#........",
            ".#++x....x++#..#++x++#........",
            ".#++++++++++#..#+++++#........",
            ".#++++++++++#..#+++++#........",
            ".############..#######........",
            "..............................",
        ]
    );
}

#[test]
fn a_viewport_smaller_than_the_art_never_wraps() {
    let low = Silhouette {
        left: 100,
        top: 900,
        width: 4,
        height: 4,
        covered: vec![true; 16],
    };
    for size in [(1200, 800), (50, 1400), (0, 0), (102, 902)] {
        for band in outline_bands(&low, size, 1) {
            assert!(band.left + band.width <= size.0 && band.top + band.height <= size.1);
        }
    }
}

/// The rule [`outline_bands`] follows, worked out pixel by pixel on a plane
/// without edges: a pixel is ringed when art lies within the rings' width,
/// unless every pixel within that width of it is so near to art too.
fn model_ring(art: &Silhouette, x: i64, y: i64, unit: i64) -> Option<[u8; 4]> {
    let covered = |x: i64, y: i64| {
        let (Ok(column), Ok(row)) = (
            u32::try_from(x - i64::from(art.left)),
            u32::try_from(y - i64::from(art.top)),
        ) else {
            return false;
        };
        column < art.width && row < art.height && art.covered[(row * art.width + column) as usize]
    };
    let near = |x: i64, y: i64, reach: i64| {
        (-reach..=reach).any(|dy| (-reach..=reach).any(|dx| covered(x + dx, y + dy)))
    };
    let reach = 3 * unit;
    let closed = (-reach..=reach).all(|dy| (-reach..=reach).all(|dx| near(x + dx, y + dy, reach)));
    if closed || !near(x, y, reach) {
        None
    } else if near(x, y, 2 * unit) {
        Some(OUTLINE_LIGHT)
    } else {
        Some(OUTLINE_DARK)
    }
}

#[test]
fn rings_follow_the_rule_at_every_side_of_the_view() {
    let check = |art: &Silhouette, size: (u32, u32), unit: u32, what: &str| {
        let mut drawn = vec![None; (size.0 * size.1) as usize];
        for band in outline_bands(art, size, unit) {
            for (index, pixel) in (0_u32..).zip(band.bytes[12..].chunks(4)) {
                let (x, y) = (
                    band.left + index % band.width,
                    band.top + index / band.width,
                );
                if pixel[3] != 0 {
                    drawn[(y * size.0 + x) as usize] = Some(<[u8; 4]>::try_from(pixel).unwrap());
                }
            }
        }
        for (index, drawn) in (0_u32..).zip(drawn) {
            let (x, y) = (index % size.0, index / size.0);
            let rule = model_ring(art, x.into(), y.into(), unit.into());
            assert_eq!(drawn, rule, "{what}: {x}, {y} of {size:?}, {art:?}");
        }
    };
    // Two rails with four clear rows between them, from the left edge on.
    let rails = Silhouette {
        left: 0,
        top: 6,
        width: 8,
        height: 6,
        covered: (0..48).map(|index| matches!(index / 8, 0 | 5)).collect(),
    };
    check(&rails, (20, 20), 1, "rails");
    let middle: Vec<_> = (0..11).map(|x| model_ring(&rails, x, 8, 1)).collect();
    assert_eq!(middle[..8], [None; 8], "the gap is clear up to the edge");
    // Random art against each side in turn, and against all four.
    let mut state = 0x9e37_79b9_u32;
    let mut random = |below: u32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state % below
    };
    for round in 0..400 {
        let unit = 1 + round % 2;
        let (width, height) = (4 + random(14), 4 + random(14));
        let (across, down) = (random(9), random(9));
        let (left, top, right, bottom) = match round % 5 {
            0 => (0, down, 9, 9),
            1 => (across, 0, 9, 9),
            2 => (across, down, 0, 9),
            3 => (across, down, 9, 0),
            _ => (0, 0, 0, 0),
        };
        let one_in = 2 + random(30);
        let art = Silhouette {
            left,
            top,
            width,
            height,
            covered: (0..width * height).map(|_| random(one_in) == 0).collect(),
        };
        let size = (left + width + right, top + height + bottom);
        check(&art, size, unit, &format!("round {round}, unit {unit}"));
    }
}

/// Times working out the outline of art of several sizes on the screen, its
/// silhouette and then its rings, and prints one line per size. ADR 0024
/// records its numbers.
#[test]
#[ignore = "a benchmark: run it in release with --ignored (ADR 0024)"]
#[allow(clippy::cast_precision_loss)]
fn outline_benchmark() {
    let (_temporary, mut app) = delete_application(pile);
    let size = scaled(&mut app, 3.0, 1.0);
    let mut quad = app.prepared.quads_of(&object("crate_a"))[0];
    for (width, height) in [(300, 300), (1200, 700), (2500, 1400), (3800, 2100)] {
        let (right, bottom) = (10.0 + width as f32, 10.0 + height as f32);
        quad.positions = [[10.0, 10.0], [right, 10.0], [right, bottom], [10.0, bottom]];
        let mut samples = [const { Vec::new() }; 3];
        for _ in 0..15 {
            let start = std::time::Instant::now();
            let art = app.prepared.silhouette(&[quad]).unwrap().unwrap();
            let drawn = start.elapsed().as_secs_f64() * 1000.0;
            assert_eq!((art.width, art.height), (width, height));
            assert!(!outline_bands(&art, size, 1).is_empty());
            let total = start.elapsed().as_secs_f64() * 1000.0;
            for (samples, value) in samples.iter_mut().zip([drawn, total - drawn, total]) {
                samples.push(value);
            }
        }
        let [silhouette, rings, total] = samples.map(|mut samples| {
            samples.sort_by(f64::total_cmp);
            samples[7]
        });
        println!(
            "{width}x{height}: silhouette_ms={silhouette:.1} rings_ms={rings:.1} total_ms={total:.1}"
        );
    }
}
