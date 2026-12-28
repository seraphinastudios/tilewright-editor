// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Looks (ADR 0025) through real SDL pointer and key events on the CPU
//! scene path: the preview of the hovered placement, V and the rows that
//! choose its look, and the selected object's look in the inspector. The
//! world is a temporary copy of the MIT neutral sample whose `marker` has
//! the variants `new` (the marker's own art) and `old` (the stone's).
// Tints are copied, never computed, so they compare exactly.
#![allow(clippy::float_cmp)]
use super::acknowledge_ui;
use super::fixtures::edit_json;
use super::stamps::{click, hover, press, press_widget};
use super::widget_point;
use super::zones::{button, route, sidebar_texts, zone_application};
use crate::prototype::Application;
use crate::prototype::look_view::{place_mark, place_quads};
use crate::prototype::still_press::ROWS_MOVED;
use crate::workspace_render::PLACE_GHOST_TINT;
use crate::workspace_ui::Control;
use sdl3::event::Event;
use sdl3::keyboard::Keycode;
use sdl3::mouse::MouseButton;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use tilewright_editor_preview::SelectionKey;
use tilewright_editor_ui::Action;
use tilewright_editor_ui::uid::SeededUidSource;
use tilewright_source::VariantChoice;

fn with_looks(root: &Path) {
    looks_of(root, "marker");
}
/// Gives `proto` the variants `new`, its own art, and `old`, the stone's.
fn looks_of(root: &Path, proto: &str) {
    edit_json(root, &format!("defs/proto/{proto}.jsonc"), |definition| {
        definition["variants"] = serde_json::json!({"new": {}, "old": {}});
        definition["mixes"] = serde_json::json!({
            "default": {"seed": 1, "of": [
                {"variant": "new", "weight": 1}, {"variant": "old", "weight": 1}]},
            "ruin": {"seed": 1, "of": [{"variant": "old", "weight": 1}]}
        });
    });
    edit_json(root, "preview.jsonc", |catalog| {
        for entry in catalog["prototypes"].as_array_mut().unwrap() {
            if entry["proto"] == proto {
                entry["variants"] =
                    serde_json::json!({"resources": {"new": proto, "old": "stone"}});
            }
        }
    });
}
/// The application in Place mode with `proto` chosen.
fn placing(proto: &str) -> (tempfile::TempDir, Application) {
    placing_in(proto, with_looks)
}
/// [`placing`], in the sample changed by `prepare`.
fn placing_in(proto: &str, prepare: impl FnOnce(&Path)) -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = zone_application(prepare);
    app.session
        .set_uid_source(Box::new(SeededUidSource::new(3)));
    press(&mut app, Keycode::P).unwrap();
    app.control(Control::PlacePalette(proto.into())).unwrap();
    acknowledge_ui(&mut app);
    (temporary, app)
}
#[allow(clippy::unnecessary_wraps)] // As every look is given.
fn always(id: &str) -> Option<VariantChoice> {
    Some(VariantChoice::Variant(id.into()))
}
fn chosen(id: &str) -> Control {
    Control::Look {
        proto: "marker".into(),
        look: always(id),
    }
}
/// The ghosts the composed frame holds.
fn presented(app: &mut Application) -> usize {
    app.refresh_ui();
    let presentation = crate::prototype::workspace_presentation(app).unwrap();
    presentation
        .scene
        .quads()
        .iter()
        .filter(|quad| quad.color == PLACE_GHOST_TINT && !quad.pickable)
        .count()
}
fn select(uid: &str, app: &Application) -> Action {
    Action::Select {
        generation: app.session.generation(),
        key: SelectionKey::Object { uid: uid.into() },
    }
}
/// The object on tile `at` that a click just placed, with its variant.
fn standing(app: &Application, at: [i64; 2]) -> (String, String) {
    let world = app.session.world();
    let chunk = world.planes()["main"].chunks.values();
    let object = chunk
        .flat_map(|chunk| chunk.objects.iter())
        .filter(|object| object.proto == "marker")
        .find(|object| {
            tilewright_editor_preview::placed_tile(world, object.uid.as_deref().unwrap())
                .is_some_and(|(_, _, tile)| tile == at)
        })
        .unwrap();
    let variant = &world.object_variant(object, 0, at).unwrap().id;
    (object.uid.clone().unwrap(), variant.clone())
}

#[test]
fn the_hovered_tile_shows_what_a_click_puts_there() {
    let (_temporary, mut app) = placing("marker");
    assert!(place_quads(&app).is_empty());
    let mut seen = std::collections::BTreeSet::new();
    for x in 0..6 {
        let at = [x, 3];
        hover(&mut app, at);
        let ghost = app.place_ghost().unwrap();
        let variant = ghost.variant.clone().unwrap();
        assert_eq!(place_quads(&app).len(), 1);
        assert_eq!(place_mark(&app).len(), 1);
        assert_eq!(presented(&mut app), 1);
        assert_eq!(
            app.status_label(),
            format!(
                "marker at ({x}, 3) looks like {variant}, picked by mix default; click to place."
            )
        );
        // The pointer resting there makes nothing again.
        let built = app.place.built.get();
        hover(&mut app, at);
        assert_eq!(presented(&mut app), 1);
        assert_eq!(app.place.built.get(), built);
        let drawn = place_quads(&app)[0];
        click(&mut app, at).unwrap();
        let (uid, placed) = standing(&app, at);
        assert_eq!(placed, variant);
        // The placed object is drawn with the same art, in the same place.
        let key = SelectionKey::Object { uid };
        let picks = &app.prepared.picks;
        let id = *picks.iter().find(|(_, other)| **other == key).unwrap().0;
        let quads = app.prepared.scene.quads();
        let real = quads.iter().find(|quad| quad.semantic_id == id).unwrap();
        assert_eq!(real.positions, drawn.positions);
        assert_eq!(real.resource_id, drawn.resource_id);
        seen.insert(variant);
    }
    assert_eq!(seen.len(), 2);
}

#[test]
fn v_and_the_rows_choose_the_next_look() {
    let (_temporary, mut app) = placing("marker");
    let texts = sidebar_texts(&mut app);
    assert!(
        texts.contains(&"Look: mix default  V".to_owned()),
        "{texts:?}"
    );
    let rows = [
        "  mix default",
        "  mix ruin",
        "  always new",
        "  always old",
    ];
    // Right under the row of the type, which does not move.
    let start = texts.iter().position(|text| text == rows[0]).unwrap();
    assert_eq!(texts[start..start + 4], rows);
    press(&mut app, Keycode::V).unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Look: mix ruin  V".to_owned()));
    press_widget(&mut app, &Control::LookNext).unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Look: always new  V".to_owned()));
    press_widget(&mut app, &chosen("old")).unwrap();
    hover(&mut app, [2, 3]);
    assert_eq!(
        app.status_label(),
        "marker at (2, 3) looks like old, fixed; click to place."
    );
    click(&mut app, [2, 3]).unwrap();
    let (uid, variant) = standing(&app, [2, 3]);
    assert_eq!(variant, "old");
    assert_eq!(
        app.session.world().object(&uid).unwrap().variant,
        always("old")
    );

    // A type without variants has no look, but shows where it goes.
    let (_temporary, mut app) = placing("stone");
    let texts = sidebar_texts(&mut app);
    assert!(!texts.iter().any(|text| text.starts_with("Look:")));
    press(&mut app, Keycode::V).unwrap();
    hover(&mut app, [4, 2]);
    assert_eq!(place_quads(&app).len(), 1);
    assert_eq!(app.status_label(), "Ready. Click a tile to place stone.");
}

/// Every type is previewed, not only those with several looks.
#[test]
fn a_type_with_one_look_is_previewed_and_one_without_a_picture_marks_its_tile() {
    let (_temporary, mut app) = placing_in("lamp", |root| {
        edit_json(root, "defs/proto/lamp.jsonc", |definition| {
            definition["variants"] = serde_json::json!({"lit": {}});
            definition["mixes"] = serde_json::json!({
                "default": {"seed": 1, "of": [{"variant": "lit", "weight": 1}]}
            });
        });
        looks_of(root, "bush");
        fs::write(root.join("preview-assets/bush.atx1"), b"broken").unwrap();
    });
    hover(&mut app, [2, 3]);
    assert_eq!((place_quads(&app).len(), presented(&mut app)), (1, 1));
    assert_eq!(
        app.status_label(),
        "lamp at (2, 3) looks like lit, picked by mix default; click to place."
    );
    // Its picture is broken: the tile alone is marked, and a click places it.
    app.control(Control::PlacePalette("bush".into())).unwrap();
    let look = always("new");
    app.tools.choose_look(app.session.world(), look).unwrap();
    acknowledge_ui(&mut app);
    hover(&mut app, [3, 3]);
    assert!(app.place_ghost().unwrap().scene.is_err());
    assert_eq!((place_mark(&app).len(), presented(&mut app)), (1, 0));
    assert_eq!(
        app.status_label(),
        "bush at (3, 3) looks like new, fixed; click to place. Tile marked: its picture cannot be used."
    );
    let depth = app.session.history().depths().0;
    click(&mut app, [3, 3]).unwrap();
    assert_eq!(app.session.history().depths().0, depth + 1);
}

/// A preview plays as the placed object will, and is played for alone: the
/// next frame of its animation is the view's next change.
#[test]
fn an_animated_preview_follows_the_clock() {
    let (_temporary, mut app) = placing_in("marker", |root| {
        with_looks(root);
        edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
            for object in chunk["objects"].as_array_mut().unwrap() {
                if object["proto"] == "marker" {
                    object["variant"] = "new".into();
                }
            }
        });
        edit_json(root, "preview.jsonc", |catalog| {
            for entry in catalog["prototypes"].as_array_mut().unwrap() {
                if entry["proto"] == "marker" {
                    entry["variants"]["resources"]["old"] = serde_json::json!({"frames": ["stone", "crate"], "millis": 100, "sync": true});
                }
            }
        });
    });
    app.control(chosen("old")).unwrap();
    acknowledge_ui(&mut app);
    let clock = app.prepared.clock_millis();
    assert_eq!(app.next_change(clock), None);
    hover(&mut app, [2, 3]);
    assert_eq!(app.next_change(clock), Some(100));
    let shown = |app: &Application| place_quads(app)[0].resource_id;
    let first = shown(&app);
    app.control(Control::AnimationStep).unwrap();
    assert_eq!(app.prepared.clock_millis(), 100);
    let second = shown(&app);
    assert_ne!(first, second);
    app.control(Control::AnimationStep).unwrap();
    assert_eq!(shown(&app), first);
    // Playing, it alone makes the view due.
    let start = Instant::now();
    app.toggle_playback(start).unwrap();
    assert!(!app.tick_playback(start));
    assert!(!app.tick_playback(start + Duration::from_millis(99)));
    assert!(app.tick_playback(start + Duration::from_millis(101)));
    assert_eq!(shown(&app), second);
}

/// A saved placement, its warning and an Undo are said until the pointer
/// reaches another tile or another look is chosen.
#[test]
fn the_words_of_a_saved_change_stand_over_the_hovered_tile() {
    let (_temporary, mut app) = placing("marker");
    app.tools
        .choose_look(app.session.world(), always("old"))
        .unwrap();
    let looks = "marker at (2, 3) looks like old, fixed; click to place.";
    hover(&mut app, [2, 3]);
    assert_eq!(app.status_label(), looks);
    click(&mut app, [2, 3]).unwrap();
    let status = app.status_label();
    assert!(
        status.starts_with("Changes saved. Adds marker "),
        "{status}"
    );
    click(&mut app, [2, 3]).unwrap();
    let status = app.status_label();
    assert!(
        status.starts_with("Changes saved. Warning: 1 marker object is already"),
        "{status}"
    );
    press(&mut app, Keycode::Z).unwrap();
    // The pointer resting there changes nothing.
    hover(&mut app, [2, 3]);
    let status = app.status_label();
    assert!(status.starts_with("Changes saved."), "{status}");
    assert!(!status.contains("Z undoes"), "{status}");
    hover(&mut app, [3, 3]);
    assert!(app.status_label().starts_with("marker at (3, 3) looks"));
    hover(&mut app, [2, 3]);
    assert_eq!(app.status_label(), looks);
    click(&mut app, [2, 3]).unwrap();
    press(&mut app, Keycode::V).unwrap();
    assert!(app.status_label().starts_with("marker at (2, 3) looks"));
    // A type the filter hides is still said to be hidden.
    press(&mut app, Keycode::Slash).unwrap();
    app.tools.input("bush").unwrap();
    press(&mut app, Keycode::Return).unwrap();
    hover(&mut app, [4, 3]);
    let status = app.status_label();
    assert!(
        status.ends_with("click to place (hidden by the filter)."),
        "{status}"
    );
}

/// A press that closes the list of looks, or hides the pinned Look row,
/// moves the rows up: the second press of a double click chooses nothing.
#[test]
fn a_double_click_that_moves_the_rows_chooses_once() {
    for first in [Control::PlacePalette("crate".into()), Control::EraseObjects] {
        let (_temporary, mut app) = placing_in("bush", |root| looks_of(root, "bush"));
        let at = widget_point(&mut app, &first);
        let mut press = |clicks| {
            acknowledge_ui(&mut app);
            let [x, y] = at;
            let result = route(
                &mut app,
                &Event::MouseButtonDown {
                    timestamp: 0,
                    window_id: 7,
                    which: 0,
                    mouse_btn: MouseButton::Left,
                    clicks,
                    x,
                    y,
                },
            );
            route(&mut app, &button(false, at)).unwrap();
            result
        };
        press(1).unwrap();
        assert_eq!(press(2), Err(ROWS_MOVED.into()), "{first:?}");
        let erasing = first == Control::EraseObjects;
        assert_eq!(app.tools.erasing_objects(), erasing);
        assert_eq!(
            app.tools.placement_choice(),
            Some(if erasing { "bush" } else { "crate" })
        );
    }
}

#[test]
fn nothing_is_previewed_where_a_click_would_place_nothing() {
    let (_temporary, mut app) = placing("marker");
    hover(&mut app, [2, 3]);
    assert_eq!(presented(&mut app), 1);
    // A press applies an edited draft first.
    app.action(select("marker_1", &app)).unwrap();
    app.control(Control::Field("label".into())).unwrap();
    assert_eq!(presented(&mut app), 1);
    app.tools.input("x").unwrap();
    assert_eq!(presented(&mut app), 0);
    app.control(Control::CancelDraft).unwrap();
    assert_eq!(presented(&mut app), 1);
    // A hidden layer, Erase objects and another mode.
    app.control(Control::LayerVisibility("item".into()))
        .unwrap();
    hover(&mut app, [3, 3]);
    assert_eq!(presented(&mut app), 0);
    app.control(Control::LayerVisibility("item".into()))
        .unwrap();
    hover(&mut app, [2, 3]);
    assert_eq!(presented(&mut app), 1);
    app.control(Control::EraseObjects).unwrap();
    hover(&mut app, [3, 3]);
    assert_eq!(presented(&mut app), 0);
    app.control(Control::Select).unwrap();
    hover(&mut app, [2, 3]);
    assert_eq!(presented(&mut app), 0);
}

#[test]
fn the_inspector_says_the_look_and_why_and_changes_it() {
    let (_temporary, mut app) = zone_application(with_looks);
    app.action(Action::Select {
        generation: app.session.generation(),
        key: SelectionKey::Object {
            uid: "marker_1".into(),
        },
    })
    .unwrap();
    let texts = sidebar_texts(&mut app);
    let row = texts
        .iter()
        .position(|text| text.starts_with("Look now: "))
        .unwrap();
    assert_eq!(texts[row + 1], "For this tile by mix default");
    assert_eq!(texts[row + 2], "Change look");
    assert!(!texts.contains(&"  always old".to_owned()));
    press_widget(&mut app, &Control::ObjectLooks).unwrap();
    let texts = sidebar_texts(&mut app);
    assert_eq!(texts[row + 2], "Change look: hide the list");
    assert_eq!(
        texts[row + 3..row + 7],
        [
            "  mix default",
            "  mix ruin",
            "  always new",
            "  always old"
        ]
    );
    let depth = app.session.history().depths().0;
    press_widget(
        &mut app,
        &Control::ObjectLook {
            proto: "marker".into(),
            look: always("old"),
        },
    )
    .unwrap();
    assert_eq!(app.session.history().depths().0, depth + 1);
    let texts = sidebar_texts(&mut app);
    assert_eq!(texts[row], "Look now: old");
    assert_eq!(texts[row + 1], "Fixed: stays when moved");
    // The look it has now is marked, and choosing it again changes nothing.
    press_widget(
        &mut app,
        &Control::ObjectLook {
            proto: "marker".into(),
            look: always("old"),
        },
    )
    .unwrap();
    assert_eq!(app.session.history().depths().0, depth + 1);
    // The list stays open, to try the next one.
    assert!(texts.contains(&"  always new".to_owned()));
    app.action(Action::Undo).unwrap();
    let texts = sidebar_texts(&mut app);
    assert_eq!(texts[row + 1], "For this tile by mix default");
}
