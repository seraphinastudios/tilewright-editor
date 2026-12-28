// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Place mode's object scatter brush through the application object and
//! real SDL pointer and key events: its rows, the press-drag-release that
//! records one `scatter_objects` change, its preview from the engine's own
//! plan, and its refusals (decisions/0026-scatter-objects.md). The world is
//! a temporary copy of the MIT neutral sample (view 8 x 6) with one catalog
//! scatter.
// Colours are copied, never computed, so they compare exactly.
#![allow(clippy::float_cmp)]
use super::acknowledge_ui;
use super::fixtures::edit_json;
use super::looks::looks_of;
use super::sculpt_mode::{drag, release};
use super::stamps::{press, press_widget, with_stamps};
use super::zones::{button, route, sidebar_texts, zone_application};
use super::{BRUSH_WINDOW, cell_pixel, widget_point};
use crate::prototype::still_press::ROWS_MOVED;
use crate::prototype::{Application, scatter_view};
use crate::workspace_render::{PLACE_GHOST_TINT, STROKE_PREVIEW_TINT};
use crate::workspace_ui::Control;
use sdl3::{event::Event, keyboard::Keycode, mouse::MouseButton};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};
use tilewright_editor_ui::Action;
use tilewright_editor_ui::brush::{Brush, BrushShape};
use tilewright_editor_ui::tools::{SCATTER_DENSITIES, ToolMode};
use tilewright_editor_ui::uid::SeededUidSource;
use tilewright_scene::ResourceId;

pub(super) fn with_scatter(root: &Path) {
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["editing"]["scatters"] = serde_json::json!([{"name": "field",
            "entries": [{"proto": "stone", "weight": 2}, {"proto": "bush", "weight": 1}],
            "density": 1000, "distance": 2,
            "ground": {"grid": "floor", "values": ["grass"]}}]);
    });
}
/// The application in Place mode with a 3x3 brush and seeded draws.
fn application() -> (tempfile::TempDir, Application) {
    application_in(with_scatter)
}
fn application_in(prepare: impl FnOnce(&Path)) -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = zone_application(prepare);
    app.session
        .set_uid_source(Box::new(SeededUidSource::new(3)));
    press(&mut app, Keycode::P).unwrap();
    assert_eq!(app.tools.mode(), ToolMode::Place);
    app.tools.set_brush(Brush {
        shape: BrushShape::Square,
        radius: 1,
    });
    acknowledge_ui(&mut app);
    (temporary, app)
}
/// The top-level objects of chunk `0_0`: uid, prototype and tile.
fn objects(app: &Application) -> BTreeSet<(String, String, [u32; 2])> {
    app.session.world().planes()["main"].chunks[&(0, 0, 0)]
        .objects
        .iter()
        .map(|object| {
            (
                object.uid.clone().unwrap(),
                object.proto.clone(),
                object.at.unwrap().map(u32::from),
            )
        })
        .collect()
}
/// The tiles marked and the ghosts drawn in the composed frame.
fn presented(app: &mut Application) -> (usize, usize) {
    app.refresh_ui();
    let presentation = crate::prototype::workspace_presentation(app).unwrap();
    let count = |tint| {
        presentation
            .scene
            .quads()
            .iter()
            .filter(|quad| quad.color == tint && !quad.pickable)
            .count()
    };
    (count(STROKE_PREVIEW_TINT), count(PLACE_GHOST_TINT))
}

/// Every picture `scene` draws and where, in draw order.
fn drawn(scene: &tilewright_scene::SceneBundle) -> Vec<([[f32; 2]; 4], ResourceId)> {
    let quads = scene.quads().iter();
    quads
        .map(|quad| (quad.positions, quad.resource_id))
        .collect()
}
/// Scatter `proto` on every tile.
fn everywhere(app: &mut Application, proto: &str) {
    app.control(Control::PlacePalette(proto.into())).unwrap();
    app.control(Control::ScatterObjects(None)).unwrap();
    for _ in SCATTER_DENSITIES {
        app.control(Control::ScatterDensity(true)).unwrap();
    }
    app.control(Control::ScatterDistance(false)).unwrap();
    acknowledge_ui(app);
}

#[test]
fn a_drag_shows_what_its_release_places_as_one_step() {
    let (_temporary, mut app) = application();
    let before = objects(&app);
    press_widget(&mut app, &Control::ScatterObjects(Some("field".into()))).unwrap();
    assert_eq!(
        app.status_label(),
        "Ready. Drag to scatter field (square 3x3 brush, 100 %, 2 apart)."
    );
    acknowledge_ui(&mut app);
    drag(&mut app, [1, 1], &[[2, 1], [2, 4]]);
    assert!(app.tools.stroking());
    let preview = app.scatter_preview().unwrap();
    let plan = preview.plan.as_ref().unwrap();
    assert!(!plan.objects.is_empty());
    let expected: BTreeSet<([u32; 2], &str)> = plan
        .objects
        .iter()
        .map(|object| {
            (
                object.at.map(|value| u32::try_from(value).unwrap()),
                ["stone", "bush"][object.entry],
            )
        })
        .collect();
    let cells = app.tools.scatter_brush().unwrap().len();
    assert_eq!(presented(&mut app), (cells, expected.len()));
    let status = app.status_label();
    assert!(
        status.starts_with(&format!("Scattering over {cells} tiles: ")),
        "{status}"
    );
    assert!(status.contains("; release to place. "), "{status}");
    // The kinds come last, where a narrow window cuts the line off.
    assert!(
        status.ends_with(" bush.") || status.ends_with(" stone."),
        "{status}"
    );
    // Frames of the same gesture plan nothing again.
    let built = app.scatter.built.get();
    presented(&mut app);
    assert_eq!(app.scatter.built.get(), built);
    let ghosts = scatter_view::scatter_ghosts(&app);
    let shown = drawn(&app.scatter_scene().unwrap().scene);

    release(&mut app, [2, 4]).unwrap();
    assert!(!app.tools.stroking());
    assert_eq!(app.session.history().depths().0, 1);
    let after = objects(&app);
    let new: Vec<_> = after.difference(&before).collect();
    let placed: BTreeSet<([u32; 2], &str)> = new
        .iter()
        .map(|(_, proto, at)| (*at, proto.as_str()))
        .collect();
    assert_eq!(placed, expected);
    // The view is the one the drag showed, in the same draw order.
    assert_eq!(drawn(&app.prepared.scene), shown);
    // Each is drawn where its ghost was, in the same art.
    let picks = &app.prepared.picks;
    for (uid, _, _) in new {
        let key = tilewright_editor_preview::SelectionKey::Object { uid: uid.clone() };
        let id = *picks.iter().find(|(_, other)| **other == key).unwrap().0;
        let quads = app.prepared.scene.quads();
        let real = quads.iter().find(|quad| quad.semantic_id == id).unwrap();
        assert!(ghosts.iter().any(
            |ghost| ghost.positions == real.positions && ghost.resource_id == real.resource_id
        ));
    }
    assert!(scatter_view::scatter_ghosts(&app).is_empty());
    press(&mut app, Keycode::Z).unwrap();
    assert_eq!(objects(&app), before);
}

#[test]
fn the_rows_scatter_the_chosen_type_or_a_catalog_scatter() {
    let (_temporary, mut app) = application();
    app.control(Control::PlacePalette("bush".into())).unwrap();
    let texts = sidebar_texts(&mut app);
    let row = texts
        .iter()
        .position(|text| text == scatter_view::SCATTER_ROW)
        .unwrap();
    assert!(texts[row - 1].starts_with("bush"), "{texts:?}");
    // No brush or scatter settings until one is chosen.
    assert!(!texts.iter().any(|text| text.starts_with("Density")));
    assert!(!texts.iter().any(|text| text.starts_with("Brush:")));
    press_widget(&mut app, &Control::ScatterObjects(None)).unwrap();
    // Every row, also those the sidebar scrolls to.
    let mut texts = sidebar_texts(&mut app);
    texts.extend(app.inspector_rows().0.into_iter().map(|row| row.0));
    for text in [
        "Brush: square 3x3",
        "Density: 20 % of the tiles",
        "Distance: at least 2 tiles",
        "Scattering: bush",
    ] {
        assert!(texts.contains(&text.to_owned()), "{text}: {texts:?}");
    }
    app.control(Control::ScatterDensity(false)).unwrap();
    app.control(Control::ScatterDistance(true)).unwrap();
    assert_eq!(
        app.status_label(),
        "Ready. Drag to scatter bush (square 3x3 brush, 15 %, 3 apart)."
    );
    // The brush keys work, as in the other brush tools.
    press(&mut app, Keycode::RightBracket).unwrap();
    assert_eq!(app.tools.brush().radius, 2);
    app.control(Control::ScatterObjects(Some("field".into())))
        .unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Scattering: field".to_owned()));
    let marked: Vec<String> = app
        .inspector_rows()
        .0
        .into_iter()
        .filter(|row| {
            row.3
                && matches!(
                    row.1,
                    Some(Control::ScatterObjects(_) | Control::PlacePalette(_))
                )
        })
        .map(|row| row.0)
        .collect();
    assert_eq!(marked, ["2 types: field"]);
    // Choosing a type places by a click again.
    app.control(Control::PlacePalette("lamp".into())).unwrap();
    assert_eq!(app.status_label(), "Ready. Click a tile to place lamp.");
    app.control(Control::ScatterObjects(Some("field".into())))
        .unwrap();
    app.control(Control::EraseObjects).unwrap();
    assert!(app.tools.object_scatter().is_none());
}

#[test]
fn escape_a_hidden_layer_and_no_room_place_nothing() {
    let (_temporary, mut app) = application();
    let before = objects(&app);
    app.control(Control::ScatterObjects(Some("field".into())))
        .unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [1, 1], &[[2, 1]]);
    press(&mut app, Keycode::Escape).unwrap();
    assert!(!app.tools.stroking());
    assert_eq!(presented(&mut app), (0, 0));
    assert_eq!(objects(&app), before);

    // Only sand under the brush: the scatter wants grass.
    acknowledge_ui(&mut app);
    drag(&mut app, [6, 1], &[]);
    let status = app.status_label();
    assert!(
        status.starts_with("Scattering over 9 tiles: ") && !status.contains("release to place"),
        "{status}"
    );
    assert_eq!(presented(&mut app), (9, 0));
    // The details give the reason whole, however narrow the status line.
    let bare = |text: &str| text.split_whitespace().collect::<String>();
    let reason = status.split_once(": ").unwrap().1.trim_end_matches('.');
    assert!(
        bare(&app.details_lines(300).join(" "))
            .contains(&bare(&format!("Release places nothing: {reason}")))
    );
    assert!(release(&mut app, [6, 1]).is_err());
    assert_eq!(objects(&app), before);

    app.control(Control::LayerVisibility("item".into()))
        .unwrap();
    app.control(Control::ScatterObjects(Some("field".into())))
        .unwrap();
    assert_eq!(
        app.status_label(),
        "Layer item is hidden: show it in the Layers list to scatter field."
    );
    assert!(app.begin_scatter_brush(1, 1).is_err());
    let expected = app.session.history().document().revision();
    let scatter = app.tools.scatter_settings(app.session.catalog()).unwrap();
    let refused = app
        .action(Action::ScatterObjects {
            plane: "main".into(),
            layer: 0,
            cells: vec![[1, 1]],
            scatter,
            seed: 1,
            expected,
        })
        .unwrap_err();
    assert!(refused.contains("hidden"), "{refused}");
}

/// Each stroke has a pattern of its own, and what is shown grows with it, in
/// the look that is placed: the mix, then each variant for good.
#[test]
fn the_preview_grows_with_each_stroke_and_has_its_look() {
    let (_temporary, mut app) = application_in(|root| looks_of(root, "marker"));
    everywhere(&mut app, "marker");
    let mut seeds = BTreeSet::new();
    for row in [0, 2, 4] {
        if row > 0 {
            press(&mut app, Keycode::V).unwrap();
            acknowledge_ui(&mut app);
        }
        app.tools.set_brush(Brush::default());
        drag(&mut app, [0, row], &[]);
        let before = (
            crate::prototype::stroke_shape(&app),
            app.status_label(),
            presented(&mut app),
        );
        assert_eq!(before.2, (1, 1));
        let at = cell_pixel(&mut app, 7, row);
        crate::prototype::native_stroke_motion(&mut app, at, true, BRUSH_WINDOW, BRUSH_WINDOW)
            .unwrap();
        assert_ne!(crate::prototype::stroke_shape(&app), before.0);
        assert_ne!(app.status_label(), before.1);
        let (marked, ghosts) = presented(&mut app);
        assert!(marked == 8 && ghosts > 4, "{ghosts}");
        seeds.insert(app.tools.scatter_brush().unwrap().seed());
        let shown = drawn(&app.scatter_scene().unwrap().scene);
        release(&mut app, [7, row]).unwrap();
        assert_eq!(drawn(&app.prepared.scene), shown, "row {row}");
        acknowledge_ui(&mut app);
    }
    assert_eq!(seeds.len(), 3);
}

/// With `sync` the objects shown play as the placed ones will; without it
/// each has a phase of its own, as placed ones have.
#[test]
fn the_preview_plays_while_it_is_dragged() {
    for sync in [true, false] {
        let (_temporary, mut app) = application_in(|root| {
            edit_json(root, "preview.jsonc", |catalog| {
                for entry in catalog["prototypes"].as_array_mut().unwrap() {
                    if entry["proto"] == "bush" {
                        entry["animation"] = serde_json::json!({"millis": 100, "sync": sync,
                            "frames": ["bush", "crate", "stone", "lamp"]});
                    }
                }
            });
        });
        everywhere(&mut app, "bush");
        let start = Instant::now();
        if !app.playback.playing {
            app.toggle_playback(start).unwrap();
        }
        app.tick_playback(start);
        acknowledge_ui(&mut app);
        drag(&mut app, [1, 1], &[[5, 1]]);
        let pictures = |app: &Application| -> Vec<ResourceId> {
            let ghosts = scatter_view::scatter_ghosts(app);
            ghosts.iter().map(|ghost| ghost.resource_id).collect()
        };
        let before = pictures(&app);
        let kinds: BTreeSet<_> = before.iter().collect();
        assert!(before.len() > 5);
        assert_eq!(kinds.len() == 1, sync, "{kinds:?}");
        assert!(app.tick_playback(start + Duration::from_millis(140)));
        assert!(app.tools.stroking());
        assert_ne!(pictures(&app), before);
        if sync {
            let shown = drawn(&app.scatter_scene().unwrap().scene);
            release(&mut app, [5, 1]).unwrap();
            assert_eq!(drawn(&app.prepared.scene), shown);
        }
    }
}

#[test]
fn a_stamp_and_a_finished_copy_end_the_scatter() {
    let (_temporary, mut app) = application_in(|root| {
        with_scatter(root);
        with_stamps(root);
    });
    let field = Control::ScatterObjects(Some("field".into()));
    app.control(field.clone()).unwrap();
    app.control(Control::StampPalette("post".into())).unwrap();
    assert!(app.tools.object_scatter().is_none());
    app.control(field.clone()).unwrap();
    assert!(app.tools.stamp_choice().is_none());
    // Copy area ends it only once something is copied.
    press(&mut app, Keycode::C).unwrap();
    press(&mut app, Keycode::Escape).unwrap();
    assert!(app.tools.object_scatter().is_some());
    super::capture::copy(&mut app, [0, 2], [3, 4]);
    assert!(app.tools.object_scatter().is_none());
    app.control(field).unwrap();
    assert!(app.tools.copy_choice().is_none());
}

/// Choosing a catalog scatter hides the pinned Look row and so moves the
/// rows up: the second press of a double click chooses nothing.
#[test]
fn a_double_click_on_a_scatter_chooses_once() {
    let (_temporary, mut app) = application_in(|root| {
        looks_of(root, "bush");
        with_scatter(root);
        edit_json(root, "preview.jsonc", |catalog| {
            let list = catalog["editing"]["scatters"].as_array_mut().unwrap();
            let mut other = list[0].clone();
            other["name"] = "field_2".into();
            list.push(other);
        });
    });
    app.control(Control::PlacePalette("bush".into())).unwrap();
    // Only the two scatters are listed, so that both rows are in the window.
    press(&mut app, Keycode::Slash).unwrap();
    app.tools.input("field").unwrap();
    press(&mut app, Keycode::Return).unwrap();
    let at = widget_point(&mut app, &Control::ScatterObjects(Some("field".into())));
    let mut click = |clicks| {
        acknowledge_ui(&mut app);
        let [x, y] = at;
        let down = Event::MouseButtonDown {
            timestamp: 0,
            window_id: 7,
            which: 0,
            mouse_btn: MouseButton::Left,
            clicks,
            x,
            y,
        };
        let result = route(&mut app, &down);
        route(&mut app, &button(false, at)).unwrap();
        result
    };
    click(1).unwrap();
    assert_eq!(click(2), Err(ROWS_MOVED.into()));
    let chosen = app.tools.object_scatter().unwrap();
    assert_eq!(chosen.preset.as_deref(), Some("field"));
}

#[test]
fn a_scatter_whose_picture_is_broken_marks_its_tiles_and_says_so() {
    let (_temporary, mut app) = application_in(|root| {
        with_scatter(root);
        std::fs::write(root.join("preview-assets/bush.atx1"), b"broken").unwrap();
    });
    app.control(Control::PlacePalette("bush".into())).unwrap();
    app.control(Control::ScatterObjects(Some("field".into())))
        .unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [1, 1], &[[3, 4]]);
    let status = app.status_label();
    assert!(
        status.contains("release to place. Tiles marked: a picture cannot be used. "),
        "{status}"
    );
    let cells = app.tools.scatter_brush().unwrap().len();
    assert_eq!(presented(&mut app), (cells, 0));
}
