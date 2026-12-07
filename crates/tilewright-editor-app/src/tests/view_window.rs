// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The moving view window: the windows the size of the catalog's view tile
//! the plane from it, and the one under the camera's centre is shown. Edits
//! are made only while it lies in the catalog's edit area (`editing.area`,
//! by default the catalog's own view).
// Camera centres move in whole tiles, so they compare exactly.
#![allow(clippy::float_cmp)]
use super::fixtures::edit_json;
use super::road::{click, enabled, points, road_application};
use super::view_refusal::steep;
use super::zones::{key, route, zone_application};
use crate::prototype::{Application, VIEW_ONLY_STATUS};
use crate::workspace_ui::Control;
use sdl3::keyboard::Keycode;
use serde_json::json;
use tilewright_editor_preview::SelectionKey;
use tilewright_editor_ui::Action;

const HOME: [i64; 4] = [0, 0, 8, 6];

fn paint(app: &mut Application, x: i64, y: i64) -> Result<(), String> {
    let expected = app.session.history().document().revision();
    app.action(Action::Paint {
        plane: "main".into(),
        layer: 0,
        grid: "floor".into(),
        x,
        y,
        proto: Some("sand".into()),
        expected,
    })
}

fn picks_column(app: &Application, column: i64) -> bool {
    app.prepared
        .cell_picks
        .values()
        .any(|key| matches!(key, SelectionKey::Cell { x, .. } if *x == column))
}

fn pan(app: &mut Application, keycode: Keycode, times: usize) {
    for _ in 0..times {
        route(app, &key(keycode)).unwrap();
    }
}

fn area(value: serde_json::Value) -> impl FnOnce(&std::path::Path) {
    move |root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["area"] = value;
        });
    }
}

/// Steep heights just right of the catalog's view, under ground art (the
/// sample leaves those tiles empty, and heights bend art only where there is
/// some): the catalog's window draws at zoom 7.45, the next one does not.
fn steep_beside(root: &std::path::Path) {
    steep_at(root, 8);
}

/// Steep heights under ground art in the window that starts at column
/// `column` (8 or 16), tiles `column + 1` to `column + 3` of rows 2 to 4:
/// at zoom 7.45 that window cannot be drawn, its neighbours can.
pub(super) fn steep_at(root: &std::path::Path, column: usize) {
    steep(root, [column + 1, 2], 512);
    edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
        let rows = chunk["terrain"]["floor"]["rows"].as_array_mut().unwrap();
        for row in &mut rows[1..6] {
            let mut text: Vec<char> = row.as_str().unwrap().chars().collect();
            text[column..column + 5].fill('g');
            *row = json!(text.into_iter().collect::<String>());
        }
    });
}

#[test]
fn the_window_tiles_the_plane_from_the_catalog_view_and_only_shows_outside_it() {
    let (_temporary, mut app) = zone_application(|_| {});
    assert_eq!(app.view.bounds, HOME);
    // Centre (4, 3) to (7, 3): still the catalog's view.
    pan(&mut app, Keycode::D, 3);
    assert_eq!(app.view.bounds, HOME);
    // To (8, 3): the next window of the tiling.
    pan(&mut app, Keycode::D, 1);
    assert_eq!(app.view.bounds, [8, 0, 8, 6]);
    assert_eq!(app.session.catalog().view().2, [8, 0, 8, 6]);
    assert!(picks_column(&app, 11) && !picks_column(&app, 3));
    // Shown, but outside the default edit area: refused.
    let refused = paint(&mut app, 9, 1).unwrap_err();
    assert!(refused.contains("outside the edit area"), "{refused}");
    assert_eq!(app.session.history().depths(), (0, 0));
    // Far out and back by another path: exactly the catalog's view again.
    pan(&mut app, Keycode::D, 20);
    pan(&mut app, Keycode::W, 10);
    assert_eq!(app.view.bounds, [24, -12, 8, 6]);
    pan(&mut app, Keycode::A, 24);
    pan(&mut app, Keycode::S, 10);
    assert_eq!(app.view.bounds, HOME);
    paint(&mut app, 2, 1).unwrap();
    assert_eq!(app.session.history().depths(), (1, 0));
}

#[test]
fn with_the_whole_plane_as_edit_area_every_window_edits_and_a_saved_change_holds_none() {
    let (_temporary, mut app) = zone_application(area(json!("plane")));
    pan(&mut app, Keycode::D, 4);
    assert_eq!(app.view.bounds, [8, 0, 8, 6]);
    paint(&mut app, 9, 1).unwrap();
    // The change is saved: nothing holds the window, which follows the
    // camera to the next one, and that window edits too.
    pan(&mut app, Keycode::D, 8);
    assert_eq!(app.view.camera.center, [16.0, 3.0]);
    assert_eq!(app.view.bounds, [16, 0, 8, 6]);
    paint(&mut app, 17, 1).unwrap();
    assert_eq!(app.session.history().depths(), (2, 0));
    // A zoom keeps the window, and the next pan moves it.
    route(&mut app, &key(Keycode::Minus)).unwrap();
    assert_eq!(app.view.bounds, [16, 0, 8, 6]);
    pan(&mut app, Keycode::D, 8);
    assert_eq!(app.view.bounds, [24, 0, 8, 6]);
}

#[test]
fn a_rectangle_edit_area_allows_the_windows_inside_it() {
    let (_temporary, mut app) = zone_application(area(json!([0, 0, 16, 6])));
    pan(&mut app, Keycode::D, 4);
    assert_eq!(app.view.bounds, [8, 0, 8, 6]);
    paint(&mut app, 9, 1).unwrap();
    pan(&mut app, Keycode::D, 8);
    assert_eq!(app.view.bounds, [16, 0, 8, 6]);
    assert!(paint(&mut app, 17, 1).is_err());
}

#[test]
fn a_pan_into_a_window_that_cannot_be_drawn_is_refused_whole() {
    // Steep heights just right of the catalog's view: its own window
    // draws at zoom 7.45, the next one does not.
    let (_temporary, mut app) = zone_application(steep_beside);
    for _ in 0..9 {
        route(&mut app, &key(Keycode::Equals)).unwrap();
    }
    assert!(app.blocked.is_none() && app.view_note.is_none());
    let key_of = SelectionKey::Cell {
        plane: "main".into(),
        layer: 0,
        grid: "floor".into(),
        x: 2,
        y: 2,
    };
    app.action(Action::Select {
        generation: app.session.generation(),
        key: key_of.clone(),
    })
    .unwrap();
    let camera = app.view.camera;
    pan(&mut app, Keycode::D, 3);
    let inside = app.view.camera;
    route(&mut app, &key(Keycode::D)).unwrap();
    // Camera, view and selection are as before the pan.
    assert_eq!(app.view.camera, inside);
    assert_ne!(inside, camera);
    assert_eq!(app.view.bounds, HOME);
    assert_eq!(app.session.catalog().view().2, HOME);
    assert_eq!(app.session.selection(), Some(&key_of));
    assert_eq!(app.status_label(), crate::prototype::PAN_REFUSED);
    // Nothing is trapped: every other pan and a zoom work from here.
    pan(&mut app, Keycode::W, 1);
    pan(&mut app, Keycode::S, 1);
    pan(&mut app, Keycode::A, 8);
    assert_eq!(app.view.bounds, [-8, 0, 8, 6]);
    pan(&mut app, Keycode::D, 1);
    assert_eq!(app.view.bounds, HOME);
    route(&mut app, &key(Keycode::Minus)).unwrap();
    assert!(app.blocked.is_none() && app.view_note.is_none());
}

#[test]
fn a_view_only_window_says_so_disables_edits_and_keeps_history_and_selection() {
    let (temporary, mut app) = zone_application(|_| {});
    paint(&mut app, 2, 1).unwrap();
    app.capture("home").unwrap();
    pan(&mut app, Keycode::D, 4);
    assert!(!app.session.catalog().editable());
    super::acknowledge_ui(&mut app);
    assert_eq!(app.status_label(), VIEW_ONLY_STATUS);
    assert_eq!(enabled(&mut app, &Control::Undo), Some(true));
    assert!(!app.session.can_edit() && app.session.can_prepare());
    // Selecting a tile of the window works; an edit is refused.
    let key_of = SelectionKey::Cell {
        plane: "main".into(),
        layer: 0,
        grid: "floor".into(),
        x: 9,
        y: 1,
    };
    app.action(Action::Select {
        generation: app.session.generation(),
        key: key_of.clone(),
    })
    .unwrap();
    assert_eq!(app.session.selection(), Some(&key_of));
    assert!(paint(&mut app, 9, 1).is_err());
    // A tile click in Place mode is refused in the view-only words, not as
    // paused editing.
    app.control(Control::Place).unwrap();
    super::acknowledge_ui(&mut app);
    let tile = super::cell_pixel(&mut app, 9, 1);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let placed = app.place_at(tile[0] as u32, tile[1] as u32);
    assert_eq!(placed.unwrap_err(), tilewright_editor_ui::VIEW_ONLY);
    app.control(Control::Select).unwrap();
    // Undo and Redo of the step made at home work here.
    app.action(Action::Undo).unwrap();
    assert_eq!(app.session.history().depths(), (0, 1));
    app.action(Action::Redo).unwrap();
    assert_eq!(app.session.history().depths(), (1, 0));
    // The frame record names the window only away from the catalog's view.
    app.capture("away").unwrap();
    let read = |name: &str| -> serde_json::Value {
        serde_json::from_slice(
            &std::fs::read(temporary.path().join(format!("evidence/{name}.json"))).unwrap(),
        )
        .unwrap()
    };
    assert!(read("home").get("view").is_none());
    assert_eq!(
        read("away")["view"],
        json!({"plane": "main", "layer": 0, "bounds": [8, 0, 8, 6], "editable": false})
    );
}

#[test]
fn a_road_being_drawn_holds_the_window() {
    let (_temporary, mut app) = road_application(1, |_| {});
    click(&mut app, [0, 2]).unwrap();
    click(&mut app, [5, 2]).unwrap();
    pan(&mut app, Keycode::D, 4);
    assert_eq!(app.view.bounds, HOME);
    assert_eq!(points(&app), [[0, 2], [5, 2]]);
    // Esc drops the road; the next pan places the window at the camera.
    route(&mut app, &key(Keycode::Escape)).unwrap();
    assert!(app.tools.road().is_none());
    pan(&mut app, Keycode::D, 1);
    assert_eq!(app.view.bounds, [8, 0, 8, 6]);
}

#[test]
fn a_held_window_clamps_the_pan_so_later_pans_and_zooms_never_pause() {
    let (_temporary, mut app) = road_application(1, |root| {
        area(json!("plane"))(root);
        steep_beside(root);
    });
    for _ in 0..9 {
        route(&mut app, &key(Keycode::Equals)).unwrap();
    }
    // A road drawn at home: the camera pans inside the window, up to its
    // edge, and never over the window that cannot be drawn.
    click(&mut app, [3, 3]).unwrap();
    click(&mut app, [4, 3]).unwrap();
    pan(&mut app, Keycode::D, 4);
    assert_eq!(app.view.camera.center, [7.0, 3.0]);
    assert_eq!(app.view.bounds, HOME);
    route(&mut app, &key(Keycode::Escape)).unwrap();
    assert!(app.tools.road().is_none());
    assert_eq!(app.view.bounds, HOME);
    assert!(app.blocked.is_none());
    // The pan into that window is refused; the others and a zoom work.
    route(&mut app, &key(Keycode::D)).unwrap();
    assert_eq!(app.status_label(), crate::prototype::PAN_REFUSED);
    assert_eq!(app.view.camera.center, [7.0, 3.0]);
    pan(&mut app, Keycode::A, 8);
    assert_eq!(app.view.bounds, [-8, 0, 8, 6]);
    pan(&mut app, Keycode::D, 1);
    assert_eq!(app.view.bounds, HOME);
    route(&mut app, &key(Keycode::Minus)).unwrap();
    assert!(app.blocked.is_none());
    paint(&mut app, 3, 1).unwrap();
}

#[test]
fn a_held_pan_at_the_window_edge_says_why() {
    let (_temporary, mut app) = road_application(1, |_| {});
    click(&mut app, [0, 2]).unwrap();
    click(&mut app, [5, 2]).unwrap();
    pan(&mut app, Keycode::D, 3);
    assert!(app.view_note.is_none());
    route(&mut app, &key(Keycode::D)).unwrap();
    assert_eq!(app.view.bounds, HOME);
    assert_eq!(app.view.camera.center, [7.0, 3.0]);
    // The road's own line says more than the held word, and shows.
    assert!(matches!(
        app.view_note,
        Some(crate::prototype::ViewNote::Held(
            crate::prototype::HELD_ROAD
        ))
    ));
    assert!(
        app.status_label()
            .starts_with("Road of sand by terrain: 2 points"),
        "{}",
        app.status_label()
    );
    // Enter builds the road, saved at once: a saved change holds nothing,
    // and the next pan moves the window.
    super::acknowledge_ui(&mut app);
    route(&mut app, &key(Keycode::Return)).unwrap();
    assert!(app.tools.road().is_none());
    assert_eq!(app.session.history().depths(), (1, 0));
    pan(&mut app, Keycode::D, 1);
    assert_eq!(app.view.bounds, [8, 0, 8, 6]);
}
