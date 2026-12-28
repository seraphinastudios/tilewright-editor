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
use super::sculpt_mode::{drag, release};
use super::stamps::{press, press_widget};
use super::zones::{sidebar_texts, zone_application};
use crate::prototype::{Application, scatter_view};
use crate::workspace_render::{PLACE_GHOST_TINT, STROKE_PREVIEW_TINT};
use crate::workspace_ui::Control;
use sdl3::keyboard::Keycode;
use std::collections::BTreeSet;
use std::path::Path;
use tilewright_editor_ui::Action;
use tilewright_editor_ui::brush::{Brush, BrushShape};
use tilewright_editor_ui::tools::ToolMode;
use tilewright_editor_ui::uid::SeededUidSource;

fn with_scatter(root: &Path) {
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["editing"]["scatters"] = serde_json::json!([{"name": "field",
            "entries": [{"proto": "stone", "weight": 2}, {"proto": "bush", "weight": 1}],
            "density": 1000, "distance": 2,
            "ground": {"grid": "floor", "values": ["grass"]}}]);
    });
}
/// The application in Place mode with a 3x3 brush and seeded draws.
fn application() -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = zone_application(with_scatter);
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
    assert!(status.contains("; release to place."), "{status}");
    // Frames of the same gesture plan nothing again.
    let built = app.scatter.built.get();
    presented(&mut app);
    assert_eq!(app.scatter.built.get(), built);
    let ghosts = scatter_view::scatter_ghosts(&app);
    let drawn = |scene: &tilewright_scene::SceneBundle| -> Vec<_> {
        let quads = scene.quads().iter();
        quads
            .map(|quad| (quad.positions, quad.resource_id))
            .collect()
    };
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
