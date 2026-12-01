// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The moving view window: the windows the size of the catalog's view tile
//! the plane from it, and the one under the camera's centre is shown. Edits
//! are made only while it lies in the catalog's edit area (`editing.area`,
//! by default the catalog's own view).
// Camera centres move in whole tiles, so they compare exactly.
#![allow(clippy::float_cmp)]
use super::proposal::edit_json;
use super::view_refusal::steep;
use super::zones::{key, route, zone_application};
use crate::prototype::Application;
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
        proto: "sand".into(),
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
    assert!(app.session.history().pending().is_none());
    // Far out and back by another path: exactly the catalog's view again.
    pan(&mut app, Keycode::D, 20);
    pan(&mut app, Keycode::W, 10);
    assert_eq!(app.view.bounds, [24, -12, 8, 6]);
    pan(&mut app, Keycode::A, 24);
    pan(&mut app, Keycode::S, 10);
    assert_eq!(app.view.bounds, HOME);
    paint(&mut app, 2, 1).unwrap();
    assert!(app.session.history().pending().is_some());
}

#[test]
fn with_the_whole_plane_as_edit_area_every_window_edits_and_a_pending_change_keeps_it() {
    let (_temporary, mut app) = zone_application(area(json!("plane")));
    pan(&mut app, Keycode::D, 4);
    assert_eq!(app.view.bounds, [8, 0, 8, 6]);
    paint(&mut app, 9, 1).unwrap();
    // While it is pending, the view stays and the camera pans inside it.
    let center = app.view.camera.center;
    pan(&mut app, Keycode::D, 8);
    assert_eq!(app.view.bounds, [8, 0, 8, 6]);
    assert_eq!(app.view.camera.center, [center[0] + 8.0, center[1]]);
    // Cancel rebuilds, and the window follows the camera at once; a zoom
    // then keeps it.
    app.action(Action::Cancel).unwrap();
    assert_eq!(app.view.bounds, [16, 0, 8, 6]);
    route(&mut app, &key(Keycode::Minus)).unwrap();
    assert_eq!(app.view.bounds, [16, 0, 8, 6]);
}

#[test]
fn a_rectangle_edit_area_allows_the_windows_inside_it() {
    let (_temporary, mut app) = zone_application(area(json!([0, 0, 16, 6])));
    pan(&mut app, Keycode::D, 4);
    assert_eq!(app.view.bounds, [8, 0, 8, 6]);
    paint(&mut app, 9, 1).unwrap();
    app.action(Action::Cancel).unwrap();
    pan(&mut app, Keycode::D, 8);
    assert_eq!(app.view.bounds, [16, 0, 8, 6]);
    assert!(paint(&mut app, 17, 1).is_err());
}

#[test]
fn a_pan_into_a_window_that_cannot_be_drawn_is_refused_whole() {
    // Steep heights just right of the catalog's view: its own window
    // draws at zoom 7.45, the next one does not.
    let (_temporary, mut app) = zone_application(|root| {
        steep(root, [9, 2], 512);
        // Ground art on those tiles, which the sample leaves empty: the
        // heights bend art only where there is some.
        edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
            let rows = chunk["terrain"]["floor"]["rows"].as_array_mut().unwrap();
            for row in &mut rows[1..6] {
                let mut text: Vec<char> = row.as_str().unwrap().chars().collect();
                text[8..13].fill('g');
                *row = json!(text.into_iter().collect::<String>());
            }
        });
    });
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
}
