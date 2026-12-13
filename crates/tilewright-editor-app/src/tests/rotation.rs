// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The sidebar's View row and facings in Place mode (ADR 0022), through
//! real SDL pointer and key events on the CPU scene path. The world is a
//! temporary copy of the MIT neutral sample drawn isometric (64 x 32), with
//! an object field `facing` (`n`, `e`, `s`, `w`) and a `facing` member on
//! `marker` whose art is the sample's own resources. Turning the view is
//! view state only: nothing is ever written.
// Positions are whole pixels at zoom 1, so they compare exactly.
#![allow(clippy::float_cmp)]
use super::acknowledge_ui;
use super::fixtures::edit_json;
use super::stamps::{click, press, press_widget};
use super::zones::{sidebar_texts, zone_application};
use crate::prototype::Application;
use crate::prototype::rotation_view::{turn_row, turned_status};
use crate::workspace_ui::Control;
use sdl3::keyboard::Keycode;
use std::path::Path;
use tilewright_editor_preview::SelectionKey;
use tilewright_editor_ui::Action;
use tilewright_editor_ui::tools::ToolMode;

/// The sample drawn isometric, with the `facing` field and member.
fn isometric_with_facings(root: &Path) {
    edit_json(root, "profile/profile.jsonc", |profile| {
        profile["projection"] =
            serde_json::json!({"kind": "isometric", "tile_width": 64, "tile_height": 32});
    });
    edit_json(root, "profile/schema/object.jsonc", |schema| {
        schema["fields"]["facing"] =
            serde_json::json!({"type": "string", "values": ["n", "e", "s", "w"]});
    });
    edit_json(root, "preview.jsonc", |catalog| {
        for entry in catalog["prototypes"].as_array_mut().unwrap() {
            if entry["proto"] == "marker" {
                entry["facing"] = serde_json::json!({"field": "facing",
                    "resources": {"n": "marker", "e": "stone", "s": "bush"},
                    "order": ["n", "e", "s", "w"]});
            }
        }
    });
}

/// Every file of the world, by path, to show nothing is written.
fn files(root: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                pending.push(entry.path());
            } else {
                found.push((entry.path(), std::fs::read(entry.path()).unwrap()));
            }
        }
    }
    found.sort();
    found
}

/// The centre of tile `[x, y]`'s quad in the prepared cell scene.
fn centre(app: &Application, [x, y]: [i64; 2]) -> [f32; 2] {
    let id = app
        .prepared
        .cell_picks
        .iter()
        .find_map(|(id, key)| match key {
            SelectionKey::Cell { x: cx, y: cy, .. } if [*cx, *cy] == [x, y] => Some(*id),
            _ => None,
        })
        .unwrap();
    let quad = app
        .prepared
        .cell_scene
        .quads()
        .iter()
        .find(|quad| quad.semantic_id == id)
        .unwrap();
    let sum = quad
        .positions
        .iter()
        .fold([0.0, 0.0], |[a, b], [x, y]| [a + x, b + y]);
    [sum[0] / 4.0, sum[1] / 4.0]
}
fn step(app: &Application, from: [i64; 2], to: [i64; 2]) -> [f32; 2] {
    let (a, b) = (centre(app, from), centre(app, to));
    [b[0] - a[0], b[1] - a[1]]
}

#[test]
fn the_view_row_turns_an_isometric_view_clockwise_and_writes_nothing() {
    // A top-down view has no View row.
    let (_flat, mut flat) = zone_application(|_| {});
    assert!(
        !sidebar_texts(&mut flat)
            .iter()
            .any(|text| text.starts_with("View: turned"))
    );
    assert!(flat.control(Control::TurnView).is_err());

    let (temporary, mut app) = zone_application(isometric_with_facings);
    let before = files(temporary.path());
    let texts = sidebar_texts(&mut app);
    // Right after the Layers row, with the other view toggles.
    let layers = texts
        .iter()
        .position(|text| text.starts_with("Layers:"))
        .unwrap();
    assert_eq!(texts[layers + 1], turn_row(0));
    assert_eq!(turn_row(0), "View: turned 0\u{b0}");
    // Unturned, +x is drawn down-right and +y down-left.
    assert_eq!(step(&app, [3, 2], [4, 2]), [32.0, 16.0]);
    assert_eq!(step(&app, [3, 2], [3, 3]), [-32.0, 16.0]);
    let expected = [
        // A quarter turn clockwise: +x down-left, +y up-left.
        ([-32.0, 16.0], [-32.0, -16.0]),
        ([-32.0, -16.0], [32.0, -16.0]),
        ([32.0, -16.0], [32.0, 16.0]),
        ([32.0, 16.0], [-32.0, 16.0]),
    ];
    for (turns, (x_step, y_step)) in (1u8..=4).zip(expected) {
        press_widget(&mut app, &Control::TurnView).unwrap();
        assert_eq!(app.view.rotation, turns % 4);
        assert_eq!(app.status_label(), turned_status(turns % 4));
        assert!(sidebar_texts(&mut app).contains(&turn_row(turns % 4)));
        assert_eq!(step(&app, [3, 2], [4, 2]), x_step, "turn {turns}");
        assert_eq!(step(&app, [3, 2], [3, 3]), y_step, "turn {turns}");
    }
    assert_eq!(
        app.status_label(),
        "View turned back to 0\u{b0}: the World as stored."
    );
    assert_eq!(files(temporary.path()), before);
}

#[test]
fn a_turned_view_places_on_the_clicked_tile_and_pans_by_screen_direction() {
    let (_temporary, mut app) = zone_application(isometric_with_facings);
    // W, unturned, as the screen shift of a tile's centre.
    let shift = |app: &mut Application| {
        let before = centre(app, [4, 3]);
        press(app, Keycode::W).unwrap();
        let after = centre(app, [4, 3]);
        press(app, Keycode::S).unwrap();
        [after[0] - before[0], after[1] - before[1]]
    };
    let unturned = shift(&mut app);
    for turns in 1..4 {
        press_widget(&mut app, &Control::TurnView).unwrap();
        assert_eq!(shift(&mut app), unturned, "turn {turns}");
    }
    press_widget(&mut app, &Control::TurnView).unwrap();
    assert_eq!(app.view.rotation, 0);

    // Placing in a turned view puts the object on the tile clicked.
    press(&mut app, Keycode::P).unwrap();
    app.control(Control::PlacePalette("stone".into())).unwrap();
    press_widget(&mut app, &Control::TurnView).unwrap();
    for at in [[5, 3], [1, 4], [6, 0]] {
        click(&mut app, at).unwrap();
        let uid = app
            .session
            .world()
            .planes()
            .values()
            .flat_map(|plane| plane.chunks.values())
            .flat_map(|chunk| chunk.objects.iter())
            .filter(|object| object.proto == "stone")
            .filter_map(|object| object.uid.clone())
            .find(|uid| {
                tilewright_editor_preview::placed_tile(app.session.world(), uid)
                    .is_some_and(|(_, _, tile)| tile == at)
            });
        assert!(uid.is_some(), "{at:?}");
    }
}

#[test]
fn r_turns_the_next_facing_and_a_click_places_it_in_one_step() {
    let (_temporary, mut app) = zone_application(isometric_with_facings);
    press(&mut app, Keycode::P).unwrap();
    app.control(Control::PlacePalette("marker".into())).unwrap();
    acknowledge_ui(&mut app);
    assert_eq!(app.tools.mode(), ToolMode::Place);
    assert_eq!(
        app.status_label(),
        "Ready. Click a tile to place marker facing n (R turns it)."
    );
    assert!(sidebar_texts(&mut app).contains(&"Facing: n  R".to_owned()));
    press(&mut app, Keycode::R).unwrap();
    press(&mut app, Keycode::R).unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Facing: s  R".to_owned()));
    press_widget(&mut app, &Control::FacingTurn).unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Facing: w  R".to_owned()));
    let undo = app.session.history().depths().0;
    click(&mut app, [5, 4]).unwrap();
    let placed = app
        .session
        .world()
        .planes()
        .values()
        .flat_map(|plane| plane.chunks.values())
        .flat_map(|chunk| chunk.objects.iter())
        .find(|object| {
            object.uid.as_deref().is_some_and(|uid| {
                tilewright_editor_preview::placed_tile(app.session.world(), uid)
                    .is_some_and(|(_, _, tile)| tile == [5, 4])
            })
        })
        .unwrap()
        .clone();
    assert_eq!(placed.proto, "marker");
    assert!(placed.fields.iter().any(|(name, value)| name == "facing"
        && *value == tilewright_source::FieldValue::String("w".into())));
    assert_eq!(app.session.history().depths().0, undo + 1);
    // `w` has no art: the view draws the default and says so.
    assert!(
        app.prepared
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "preview.facing-default")
    );
    app.action(Action::Undo).unwrap();
    assert!(
        app.session
            .world()
            .object(placed.uid.as_deref().unwrap())
            .is_none()
    );
    // Another prototype has no facing: R is Reopen again.
    app.control(Control::PlacePalette("stone".into())).unwrap();
    assert!(
        !sidebar_texts(&mut app)
            .iter()
            .any(|text| text.starts_with("Facing:"))
    );
    acknowledge_ui(&mut app);
    press(&mut app, Keycode::R).unwrap();
    assert_eq!(app.tools.mode(), ToolMode::Place);
    assert_eq!(
        app.session.status().message,
        "Reopen verified committed source revision"
    );
}

#[test]
fn move_nudges_keep_their_screen_direction_in_a_turned_view() {
    let (_temporary, mut app) = zone_application(isometric_with_facings);
    app.control(Control::Move).unwrap();
    let tile = |app: &Application| {
        tilewright_editor_preview::placed_tile(app.session.world(), "marker_1")
            .unwrap()
            .2
    };
    for turns in 0..4u8 {
        app.view.rotation = turns;
        app.rebuild().unwrap();
        app.action(Action::Select {
            generation: app.view.frame_revision,
            key: SelectionKey::Object {
                uid: "marker_1".into(),
            },
        })
        .unwrap();
        acknowledge_ui(&mut app);
        for (keycode, expected) in [
            (Keycode::Right, [32.0, 16.0]),
            (Keycode::Left, [-32.0, -16.0]),
            (Keycode::Down, [-32.0, 16.0]),
            (Keycode::Up, [32.0, -16.0]),
        ] {
            let before = tile(&app);
            press(&mut app, keycode).unwrap();
            let after = tile(&app);
            assert_eq!(
                step(&app, before, after),
                expected,
                "turn {turns} {keycode:?}"
            );
        }
    }
}

#[test]
fn the_facing_row_says_how_a_turned_view_shows_the_facing() {
    let (_temporary, mut app) = zone_application(isometric_with_facings);
    press(&mut app, Keycode::P).unwrap();
    app.control(Control::PlacePalette("marker".into())).unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Facing: n  R".to_owned()));
    press_widget(&mut app, &Control::TurnView).unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Facing: n (seen as e)  R".to_owned()));
    press(&mut app, Keycode::R).unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Facing: e (seen as s)  R".to_owned()));
}
