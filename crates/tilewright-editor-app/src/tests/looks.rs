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
use crate::prototype::look_view::{GHOST_AND_MARK_OMITTED, place_mark, place_quads};
use crate::prototype::still_press::ROWS_MOVED;
use crate::workspace_render::PLACE_GHOST_TINT;
use crate::workspace_ui::{Control, Hit, WorkspaceUi};
use sdl3::event::{Event, WindowEvent};
use sdl3::keyboard::Keycode;
use sdl3::mouse::MouseButton;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use tilewright_editor_preview::SelectionKey;
use tilewright_editor_ui::Action;
use tilewright_editor_ui::tools::ToolMode;
use tilewright_editor_ui::uid::SeededUidSource;
use tilewright_render_testkit::{ReferenceRenderer, offscreen_target};
use tilewright_scene::{Layer, Quad, SceneBundle, SceneLimits};
use tilewright_source::{FieldValue, VariantChoice};

fn with_looks(root: &Path) {
    looks_of(root, "marker");
}
/// Gives `proto` the variants `new`, its own art, and `old`, the stone's.
pub(super) fn looks_of(root: &Path, proto: &str) {
    looks_named(root, proto, ["new", "old"]);
}
/// [`looks_of`], with other names for the two variants.
fn looks_named(root: &Path, proto: &str, [new, old]: [&str; 2]) {
    edit_json(root, &format!("defs/proto/{proto}.jsonc"), |definition| {
        definition["variants"] = serde_json::json!({new: {}, old: {}});
        definition["mixes"] = serde_json::json!({
            "default": {"seed": 1, "of": [
                {"variant": new, "weight": 1}, {"variant": old, "weight": 1}]},
            "ruin": {"seed": 1, "of": [{"variant": old, "weight": 1}]}
        });
    });
    edit_json(root, "preview.jsonc", |catalog| {
        for entry in catalog["prototypes"].as_array_mut().unwrap() {
            if entry["proto"] == proto {
                entry["variants"] = serde_json::json!({"resources": {new: proto, old: "stone"}});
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
/// The pointer leaves the window.
fn leave(app: &mut Application) {
    let event = Event::Window {
        timestamp: 0,
        window_id: 7,
        win_event: WindowEvent::MouseLeave,
    };
    route(app, &event).unwrap();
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
    // Nor do they stand once the pointer has been on a panel.
    click(&mut app, [2, 3]).unwrap();
    let [x, y] = widget_point(&mut app, &Control::LookNext);
    let motion = Event::MouseMotion {
        timestamp: 0,
        window_id: 7,
        which: 0,
        mousestate: sdl3::mouse::MouseState::from_sdl_state(0),
        x,
        y,
        xrel: 0.0,
        yrel: 0.0,
    };
    route(&mut app, &motion).unwrap();
    hover(&mut app, [2, 3]);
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

/// V, a zoom and a pan renew the preview under a pointer that rests.
#[test]
fn the_preview_follows_the_look_and_the_view_under_a_resting_pointer() {
    let (_temporary, mut app) = placing("marker");
    hover(&mut app, [2, 3]);
    let mut looks = std::collections::BTreeSet::new();
    for _ in 0..4 {
        press(&mut app, Keycode::V).unwrap();
        let variant = app.place_ghost().unwrap().variant.clone().unwrap();
        assert!(
            app.status_label()
                .contains(&format!("looks like {variant}"))
        );
        looks.insert((variant, place_quads(&app)[0].resource_id));
    }
    assert_eq!(looks.len(), 2, "each look has its own art: {looks:?}");
    for (there, back) in [(Keycode::Plus, Keycode::Minus), (Keycode::D, Keycode::A)] {
        hover(&mut app, [2, 3]);
        let before = place_quads(&app)[0].positions;
        press(&mut app, there).unwrap();
        hover(&mut app, [2, 3]);
        let after = place_quads(&app)[0].positions;
        assert_ne!(after, before, "{there:?}");
        // The mark of its tile moved with it.
        let edge = |of: [[f32; 2]; 4]| of.map(|[x, _]| x);
        let mark = edge(place_mark(&app)[0].positions);
        let least = |of: [f32; 4]| of.into_iter().fold(f32::MAX, f32::min);
        let most = |of: [f32; 4]| of.into_iter().fold(f32::MIN, f32::max);
        assert!(least(edge(after)) < most(mark) && least(mark) < most(edge(after)));
        press(&mut app, back).unwrap();
    }
}

/// Two long names that differ in the middle or at the end read apart, V and
/// "click to place" stay in view, in a small window too.
#[test]
fn long_names_of_looks_read_apart() {
    let ids = ["broadleaf_tree_young", "broadleaf_tree_young_dead"];
    let long = |tail: &str| format!("a_long_name_of_a_look_that_says_what_grows_in_the_{tail}");
    for ids in [ids.map(str::to_owned), ["wood", "fen"].map(long)] {
        for size in [super::BRUSH_WINDOW, (720, 480)] {
            let (_temporary, mut app) = placing_in("marker", |root| {
                looks_named(root, "marker", [&ids[0], &ids[1]]);
            });
            app.ui = WorkspaceUi::new(size, size);
            app.view.camera.width = size.0;
            app.view.camera.height = size.1;
            app.rebuild().unwrap();
            app.tools
                .choose_look(app.session.world(), always(&ids[1]))
                .unwrap();
            app.refresh_ui();
            let laid = |app: &Application, starts: &str| -> Vec<String> {
                let widgets = app.ui.widgets.iter();
                widgets
                    .filter(|widget| widget.text.starts_with(starts))
                    .map(|widget| widget.text.clone())
                    .collect()
            };
            let pinned = laid(&app, "Look: always ");
            assert!(pinned[0].ends_with("  V"), "{size:?} {pinned:?}");
            hover(&mut app, [2, 3]);
            app.refresh_ui();
            let status = laid(&app, "marker ");
            assert!(
                status.iter().any(|text| text.contains("; click to place.")),
                "{size:?} {status:?}"
            );
            // A small window shows them one after the other.
            let mut rows: Vec<String> = Vec::new();
            for scroll in 0..30 {
                app.sidebar_scroll = scroll;
                app.refresh_ui();
                for row in laid(&app, "  always ") {
                    if !rows.contains(&row) {
                        rows.push(row);
                    }
                }
            }
            assert_eq!(rows.len(), 2, "{size:?} {rows:?}");
            for id in &ids {
                let tail = &id[id.len() - 4..];
                let ends = rows.iter().filter(|row| row.ends_with(tail));
                assert_eq!(ends.count(), 1, "{size:?} {rows:?}");
            }
            // Words after the name do not eat it up.
            press(&mut app, Keycode::Slash).unwrap();
            app.tools.input("bush").unwrap();
            press(&mut app, Keycode::Return).unwrap();
            hover(&mut app, [2, 3]);
            app.refresh_ui();
            let status = laid(&app, "marker ");
            let tail = &ids[1][ids[1].len() - 4..];
            assert!(
                status.iter().any(|text| text.contains(tail)),
                "{size:?} {status:?}"
            );
        }
    }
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
    // The click picks a portal's target instead.
    app.action(select("gate_east", &app)).unwrap();
    app.control(Control::PortalPick).unwrap();
    hover(&mut app, [2, 3]);
    assert_eq!(app.tools.mode(), ToolMode::Place);
    assert_eq!(presented(&mut app), 0);
    app.control(Control::PortalPick).unwrap();
    hover(&mut app, [2, 3]);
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

/// The look is the one of the object's own tile; a value the object leaves
/// to its look is said to come from it, and one it sets itself is not.
#[test]
fn the_inspector_reads_the_look_on_the_objects_own_tile() {
    let (_temporary, mut app) = zone_application(|root| {
        with_looks(root);
        edit_json(root, "defs/proto/marker.jsonc", |definition| {
            definition["variants"]["new"]["label"] = "New marker".into();
            definition["variants"]["old"]["label"] = "Old marker".into();
        });
        edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
            for object in chunk["objects"].as_array_mut().unwrap() {
                if object["uid"] == "marker_2" {
                    object["fields"].as_object_mut().unwrap().remove("label");
                }
            }
        });
    });
    app.session
        .set_uid_source(Box::new(SeededUidSource::new(3)));
    app.action(select("marker_2", &app)).unwrap();
    let variant = {
        let world = app.session.world();
        let (_, layer, tile) = tilewright_editor_preview::placed_tile(world, "marker_2").unwrap();
        let object = world.object("marker_2").unwrap();
        world
            .object_variant(object, layer, tile)
            .unwrap()
            .id
            .clone()
    };
    let label = if variant == "old" {
        "Old marker"
    } else {
        "New marker"
    };
    let texts = sidebar_texts(&mut app);
    assert!(texts.contains(&format!("Look now: {variant}")), "{texts:?}");
    let row = texts
        .iter()
        .position(|text| *text == format!("label = {label} (from its look)"))
        .unwrap_or_else(|| panic!("{texts:?}"));
    assert_eq!(texts[row + 1], "Set by its look: enter your own");
    // The field opens with the value that is shown.
    app.control(Control::Field("label".into())).unwrap();
    assert_eq!(app.tools.draft_text(), Some(label));
    // Left as it opened it is no edit; an edited one is the object's own.
    let own = |app: &Application| {
        let object = app.session.world().object("marker_2").unwrap();
        let mut fields = object.fields.iter();
        fields
            .find(|(name, _)| name == "label")
            .map(|(_, value)| value.clone())
    };
    acknowledge_ui(&mut app);
    press(&mut app, Keycode::Return).unwrap();
    assert_eq!(own(&app), None);
    app.control(Control::Field("label".into())).unwrap();
    app.tools.input("s").unwrap();
    acknowledge_ui(&mut app);
    press(&mut app, Keycode::Return).unwrap();
    assert_eq!(own(&app), Some(FieldValue::String(format!("{label}s"))));
    app.action(select("marker_1", &app)).unwrap();
    let texts = sidebar_texts(&mut app);
    assert!(!texts.iter().any(|text| text.contains("(from its look)")));

    // Another tile, the other look: placed over several, each is its own.
    press(&mut app, Keycode::P).unwrap();
    app.control(Control::PlacePalette("marker".into())).unwrap();
    acknowledge_ui(&mut app);
    let mut seen = std::collections::BTreeSet::new();
    for x in 0..6 {
        click(&mut app, [x, 3]).unwrap();
        let (uid, variant) = standing(&app, [x, 3]);
        app.action(select(&uid, &app)).unwrap();
        app.sidebar_scroll = 0;
        let texts = sidebar_texts(&mut app);
        assert!(texts.contains(&format!("Look now: {variant}")), "{texts:?}");
        seen.insert(variant);
    }
    assert_eq!(seen.len(), 2);
}

#[test]
fn a_look_that_cannot_be_changed_says_why() {
    // The type is not granted.
    let (_temporary, mut app) = zone_application(|root| {
        with_looks(root);
        edit_json(root, "preview.jsonc", |catalog| {
            let grants = catalog["editing"]["objects"].as_array_mut().unwrap();
            grants.retain(|grant| grant["proto"] != "marker");
        });
    });
    app.action(select("marker_1", &app)).unwrap();
    let texts = sidebar_texts(&mut app);
    assert!(
        texts.contains(&"Change look: not allowed".to_owned()),
        "{texts:?}"
    );
    // The type is granted, and the view outside the edit area.
    let (_temporary, mut app) = zone_application(|root| {
        with_looks(root);
        edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
            let far = serde_json::json!({"uid": "far", "at": [10, 2], "proto": "marker", "layer": "item"});
            chunk["objects"].as_array_mut().unwrap().push(far);
        });
    });
    for _ in 0..12 {
        press(&mut app, Keycode::D).unwrap();
    }
    assert!(!app.session.catalog().editable());
    app.action(select("far", &app)).unwrap();
    let texts = sidebar_texts(&mut app);
    assert!(
        texts.contains(&"Change look: only shown here".to_owned()),
        "{texts:?}"
    );
}

/// A variant's row shows that variant's picture, and a blocked session
/// keeps the look that was chosen.
#[test]
fn a_look_row_has_its_own_picture_and_a_blocked_session_keeps_the_look() {
    let (temporary, mut app) = placing("marker");
    app.refresh_ui();
    let picture = |control: &Control| {
        let mut widgets = app.ui.widgets.iter();
        let widget = widgets.find(|widget| widget.control.as_ref() == Some(control));
        widget.unwrap().thumbnail.as_ref().unwrap().digest
    };
    let own = picture(&Control::PlacePalette("marker".into()));
    assert_eq!(picture(&chosen("new")), own);
    assert_ne!(picture(&chosen("old")), own);
    let catalog = temporary.path().join("world/preview.jsonc");
    let original = fs::read(&catalog).unwrap();
    fs::write(&catalog, [original.as_slice(), b"\n"].concat()).unwrap();
    assert!(app.action(Action::Reopen).is_err());
    let before = app
        .tools
        .look_choice(app.session.world())
        .map(Option::<&VariantChoice>::cloned);
    assert!(press(&mut app, Keycode::V).is_err());
    assert_eq!(
        app.tools
            .look_choice(app.session.world())
            .map(Option::<&VariantChoice>::cloned),
        before
    );
}

/// The World's part of the frame as it is drawn, without the mark of the
/// hovered tile and with the preview in full color.
fn world_pixels(app: &mut Application) -> Vec<u8> {
    app.refresh_ui();
    let marks = place_mark(app);
    let frame = crate::prototype::workspace_presentation(app).unwrap();
    let marked = |quad: &Quad| {
        let same = |mark: &Quad| (mark.positions, mark.color) == (quad.positions, quad.color);
        marks.iter().any(same)
    };
    let quads = frame.scene.quads().iter();
    let world = quads
        .filter(|quad| quad.layer == Layer::World && !marked(quad))
        .map(|quad| {
            let color = if quad.color == PLACE_GHOST_TINT {
                [1.0; 4]
            } else {
                quad.color
            };
            Quad { color, ..*quad }
        });
    let view = &frame.scene;
    let (clock, clear) = (view.clock_millis(), view.clear_color());
    let limits = SceneLimits::default();
    let scene = SceneBundle::from_quads(
        view.revision(),
        clock,
        view.viewport(),
        clear,
        world,
        limits,
    );
    let (scene, resources) = (scene.unwrap(), frame.resources.clone());
    let size = view.viewport();
    let mut renderer = ReferenceRenderer::new(offscreen_target(size.width, size.height)).unwrap();
    tilewright_editor_preview::render_scene(&mut renderer, &scene, resources)
        .unwrap()
        .rgba8
}

/// The copies drawn over the World move with it: with an object selected or
/// none, and the zones shown, the frame with the preview is the frame after
/// the click, also where ground stands in front of objects.
#[test]
fn the_frame_with_a_preview_is_the_frame_after_the_click() {
    let (_temporary, mut app) = placing_in("marker", |root| {
        with_looks(root);
        edit_json(root, "profile/profile.jsonc", |profile| {
            profile["projection"] =
                serde_json::json!({"kind": "isometric", "tile_width": 64, "tile_height": 32});
        });
        let heights: Vec<Vec<i64>> = (0..32)
            .map(|y| (0..32).map(|x| (x * 7 + y * 5) % 5 * 6).collect())
            .collect();
        edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
            chunk["terrain"]["height"] = serde_json::json!({"rows": heights});
        });
    });
    app.control(Control::ZoneOverlay).unwrap();
    let nothing = |app: &Application| Action::Select {
        generation: app.session.generation(),
        key: SelectionKey::Cell {
            plane: "main".into(),
            layer: 0,
            grid: "floor".into(),
            x: 0,
            y: 5,
        },
    };
    for (at, selected) in [
        ([2, 3], false),
        ([3, 1], true),
        ([4, 2], false),
        ([1, 2], true),
    ] {
        let choose = |app: &mut Application| {
            let action = if selected {
                select("marker_1", app)
            } else {
                nothing(app)
            };
            app.action(action).unwrap();
        };
        choose(&mut app);
        hover(&mut app, at);
        assert_eq!(presented(&mut app), 1);
        let shown = world_pixels(&mut app);
        click(&mut app, at).unwrap();
        choose(&mut app);
        leave(&mut app);
        assert_eq!(presented(&mut app), 0);
        assert!(world_pixels(&mut app) == shown, "{at:?} {selected}");
    }
}

/// A frame too full for the preview says so, also when the tile's mark has
/// no room either.
#[test]
fn a_frame_without_room_for_the_preview_says_so() {
    let (_temporary, mut app) = placing("marker");
    app.control(Control::ZoneOverlay).unwrap();
    hover(&mut app, [2, 3]);
    assert_eq!(presented(&mut app), 1);
    let full = crate::prototype::workspace_presentation(&mut app).unwrap();
    app.frame_limits.maximum_quads = full.scene.quads().len();
    while !app.preview_omitted {
        app.frame_limits.maximum_quads -= 1;
        let shown = presented(&mut app);
        let said = !app.status_label().ends_with("click to place.");
        assert_eq!(said, shown == 0);
    }
    let status = app.status_label();
    assert!(status.ends_with(GHOST_AND_MARK_OMITTED), "{status}");
}

/// A playing view is due for the object under the pointer now, not for the
/// one of the tile before.
#[test]
fn a_playing_view_is_due_for_the_preview_on_the_next_tile() {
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
    let mut tile = |variant: &str| {
        (0..6)
            .map(|x| [x, 3])
            .find(|at| {
                hover(&mut app, *at);
                app.place_ghost().unwrap().variant.as_deref() == Some(variant)
            })
            .unwrap()
    };
    let (still, moving) = (tile("new"), tile("old"));
    hover(&mut app, still);
    let start = Instant::now();
    assert!(!app.tick_playback(start));
    assert!(!app.tick_playback(start + Duration::from_millis(150)));
    hover(&mut app, moving);
    assert!(app.tick_playback(start + Duration::from_millis(151)));
}

/// Of the rows that choose what a click puts down, the rest of a quick run
/// is refused where another row was; a slow press never is.
#[test]
fn only_a_quick_second_press_on_another_choice_is_refused() {
    let (_temporary, mut app) = placing("marker");
    let at = (1100, 400);
    for row in [
        Control::PlacePalette("crate".into()),
        Control::StampPalette("camp".into()),
        Control::EraseObjects,
        chosen("old"),
        Control::LookNext,
    ] {
        for (clicks, refused) in [(1, false), (2, true)] {
            app.pointer_moved(None);
            assert!(!app.refuse_press(at, &Hit::Control(Control::ZoneParents), 1));
            let hit = Hit::Control(row.clone());
            assert_eq!(app.refuse_press(at, &hit, clicks), refused, "{row:?}");
        }
        // The same row twice is what a double click on it means.
        let hit = Hit::Control(row.clone());
        app.pointer_moved(None);
        assert!(!app.refuse_press(at, &hit, 1));
        assert!(!app.refuse_press(at, &hit, 2), "{row:?}");
    }
}
