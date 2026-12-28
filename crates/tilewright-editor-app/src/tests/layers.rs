// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The sidebar's Layers row and list (ADR 0021, E3): each render layer of the
//! profile shown or hidden for the session, through real SDL pointer
//! events on the CPU scene path. The world is a temporary copy of the MIT
//! neutral sample: ground layers `floor` and `edge`, placed objects on
//! `item`. Hiding is view state only: nothing is ever written.
use super::zones::{key, route, sidebar_texts};
use super::{BRUSH_WINDOW, cell_pixel, delete_application, widget_point};
use crate::prototype::Application;
use crate::prototype::layers_view::{HIDDEN_CHANGED, hidden_line, hidden_refusal};
use crate::workspace_ui::Control;
use sdl3::keyboard::Keycode;
use std::{collections::BTreeSet, fs, path::Path};
use tilewright_editor_preview::SelectionKey;
use tilewright_editor_ui::Action;
use tilewright_editor_ui::tools::ToolMode;

/// Every file of the world, by path, to show nothing is written.
fn files(root: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                pending.push(entry.path());
            } else {
                found.push((entry.path(), fs::read(entry.path()).unwrap()));
            }
        }
    }
    found.sort();
    found
}

/// A click on the Layers row of `name`, through the real pointer path,
/// first opening the Layers list when it is folded.
fn toggle(app: &mut Application, name: &str) {
    if !app.layers.listed {
        super::acknowledge_ui(app);
        let row = widget_point(app, &Control::LayerList);
        crate::prototype::native_pointer(app, row, BRUSH_WINDOW, BRUSH_WINDOW).unwrap();
        assert!(app.layers.listed);
    }
    super::acknowledge_ui(app);
    let row = widget_point(app, &Control::LayerVisibility(name.into()));
    crate::prototype::native_pointer(app, row, BRUSH_WINDOW, BRUSH_WINDOW).unwrap();
}

/// The Layers rows: their text and whether each shows its layer.
fn layer_rows(app: &mut Application) -> Vec<(String, bool)> {
    app.refresh_ui();
    app.ui
        .widgets
        .iter()
        .filter(|widget| matches!(widget.control, Some(Control::LayerVisibility(_))))
        .map(|widget| (widget.text.clone(), widget.active))
        .collect()
}

/// The `count` sidebar rows after the height toggle.
fn after_heights(app: &mut Application, count: usize) -> Vec<String> {
    let texts = sidebar_texts(app);
    let heights = texts
        .iter()
        .position(|text| text.starts_with("Show heights") || text.starts_with("Hide heights"))
        .unwrap();
    texts[heights + 1..heights + 1 + count].to_vec()
}

/// The object uids the World scene can pick.
fn picked_objects(app: &Application) -> BTreeSet<String> {
    app.prepared
        .picks
        .values()
        .filter_map(|key| match key {
            SelectionKey::Object { uid } => Some(uid.clone()),
            SelectionKey::Cell { .. } => None,
        })
        .collect()
}

#[test]
fn each_layers_row_shows_or_hides_its_layer_for_the_session_and_writes_nothing() {
    let (temporary, mut app) = delete_application(|_| {});
    let world = temporary.path().join("world");
    let before = files(&world);
    let frame = app.prepared.reference_frame().unwrap();
    let objects = picked_objects(&app);
    assert_eq!(objects.len(), 4);
    // One folded row with the view toggles, right after the height
    // toggle; opened, it lists each render layer in the profile's order.
    assert_eq!(after_heights(&mut app, 1), ["Layers: all shown"]);
    assert!(layer_rows(&mut app).is_empty());
    assert!(app.details_lines(1000).is_empty());
    app.control(Control::LayerList).unwrap();
    assert_eq!(
        after_heights(&mut app, 4),
        [
            "Layers: all shown",
            "floor: shown",
            "edge: shown",
            "item: shown"
        ]
    );
    app.control(Control::LayerList).unwrap();
    assert!(!app.layers.listed);
    // There in every mode, the Place palette filter's too.
    for mode in [
        Control::Terrain,
        Control::Zone,
        Control::Anchor,
        Control::Place,
    ] {
        app.control(mode).unwrap();
        assert_eq!(after_heights(&mut app, 1), ["Layers: all shown"]);
    }
    app.control(Control::PaletteFilter).unwrap();
    app.tools.input("lamp").unwrap();
    assert_eq!(after_heights(&mut app, 1), ["Layers: all shown"]);
    app.tools.clear_filter();
    app.control(Control::Select).unwrap();

    toggle(&mut app, "item");
    assert_eq!(app.view.hidden_layers, BTreeSet::from(["item".to_owned()]));
    assert_eq!(
        layer_rows(&mut app),
        [
            ("floor: shown".to_owned(), true),
            ("edge: shown".to_owned(), true),
            ("item: hidden".to_owned(), false)
        ]
    );
    assert_eq!(
        app.status_label(),
        "Layer item hidden: it is not drawn or picked until shown again."
    );
    assert_eq!(app.details_lines(1000), [hidden_line(&["item"])]);
    assert_eq!(
        hidden_line(&["item"]),
        "Hidden layers, not drawn or picked: item. The Layers row lists them to show."
    );
    // Folded, the row counts them.
    app.control(Control::LayerList).unwrap();
    assert_eq!(after_heights(&mut app, 1), ["Layers: 1 of 3 hidden"]);
    app.control(Control::LayerList).unwrap();
    assert!(picked_objects(&app).is_empty());
    assert_ne!(app.prepared.reference_frame().unwrap(), frame);
    // Kept across modes; the next input's status replaces the note, the
    // details keep saying it.
    app.control(Control::Terrain).unwrap();
    app.control(Control::Select).unwrap();
    assert!(app.view.hidden_layers.contains("item"));
    assert!(picked_objects(&app).is_empty());
    assert_eq!(
        app.status_label(),
        "Ready. Select an object or choose Terrain."
    );
    assert_eq!(app.details_lines(1000).len(), 1);

    // Showing it again draws exactly what was drawn before.
    toggle(&mut app, "item");
    assert!(app.view.hidden_layers.is_empty());
    assert_eq!(app.status_label(), "Layer item shown.");
    assert_eq!(picked_objects(&app), objects);
    assert_eq!(app.prepared.reference_frame().unwrap(), frame);
    assert!(app.details_lines(1000).is_empty());

    // A ground layer hides its terrain cells; hidden layers are named in
    // the profile's order, whatever order they were hidden in.
    toggle(&mut app, "floor");
    assert!(app.prepared.picks.values().all(|key| match key {
        SelectionKey::Cell { grid, .. } => grid == "edge",
        SelectionKey::Object { .. } => true,
    }));
    // Hidden as edge then floor (in name order, too, edge before floor),
    // listed in the profile's order, floor before edge.
    toggle(&mut app, "floor");
    toggle(&mut app, "edge");
    toggle(&mut app, "floor");
    toggle(&mut app, "item");
    assert!(app.prepared.picks.is_empty());
    assert_eq!(
        app.details_lines(1000),
        [
            "Hidden layers, not drawn or picked: floor, edge, item. The Layers row lists them to show."
        ]
    );
    // Nothing was ever saved or written.
    assert_eq!(app.session.history().depths(), (0, 0));
    assert!(app.recovery.records().is_empty());
    assert_eq!(files(&world), before);
}

#[test]
fn a_selection_on_a_layer_that_becomes_hidden_is_cleared() {
    let (_temporary, mut app) = delete_application(|_| {});
    app.select_visible_object(crate::prototype::Capability::Delete)
        .unwrap();
    assert!(matches!(
        app.session.selection(),
        Some(SelectionKey::Object { .. })
    ));
    // Hiding another layer keeps it.
    toggle(&mut app, "edge");
    assert!(app.session.selection().is_some());
    toggle(&mut app, "item");
    assert_eq!(app.session.selection(), None);
    // A selected cell of the grid is cleared when its ground layer hides,
    // not when the objects' layer does. Anchor mode selects a tile.
    toggle(&mut app, "item");
    app.control(Control::Anchor).unwrap();
    super::acknowledge_ui(&mut app);
    let tile = cell_pixel(&mut app, 2, 1);
    crate::prototype::native_pointer(&mut app, tile, BRUSH_WINDOW, BRUSH_WINDOW).unwrap();
    assert!(matches!(
        app.session.selection(),
        Some(SelectionKey::Cell { grid, x: 2, y: 1, .. }) if grid == "floor"
    ));
    toggle(&mut app, "item");
    assert!(app.session.selection().is_some());
    toggle(&mut app, "floor");
    assert_eq!(app.session.selection(), None);
    assert_eq!(app.session.history().depths(), (0, 0));
}

#[test]
fn placing_onto_a_hidden_layer_is_refused_and_showing_it_places_again() {
    let (temporary, mut app) = delete_application(|_| {});
    app.session
        .set_uid_source(Box::new(tilewright_editor_ui::uid::SeededUidSource::new(7)));
    let chunk = temporary
        .path()
        .join("world/planes/main/layers/0/0_0.jsonc");
    let original = fs::read(&chunk).unwrap();
    toggle(&mut app, "item");
    route(&mut app, &key(Keycode::P)).unwrap();
    assert_eq!(app.tools.mode(), ToolMode::Place);
    // The status line says so before any click.
    assert_eq!(
        app.status_label(),
        "Layer item is hidden: show it in the Layers list to place bush."
    );
    super::acknowledge_ui(&mut app);
    let tile = cell_pixel(&mut app, 6, 1);
    let refused =
        crate::prototype::native_pointer(&mut app, tile, BRUSH_WINDOW, BRUSH_WINDOW).unwrap_err();
    assert_eq!(refused, hidden_refusal("item"));
    assert_eq!(
        refused,
        "Layer item is hidden: show it in the sidebar's Layers list to edit it. Nothing was saved."
    );
    assert_eq!(app.session.history().depths(), (0, 0));
    assert!(app.recovery.records().is_empty());
    assert_eq!(fs::read(&chunk).unwrap(), original);

    // Shown again, the same click places.
    app.control(Control::LayerVisibility("item".into()))
        .unwrap();
    assert_eq!(app.status_label(), "Layer item shown.");
    super::acknowledge_ui(&mut app);
    let tile = cell_pixel(&mut app, 6, 1);
    crate::prototype::native_pointer(&mut app, tile, BRUSH_WINDOW, BRUSH_WINDOW).unwrap();
    assert_eq!(app.session.history().depths(), (1, 0));
}

#[test]
#[allow(clippy::too_many_lines)] // One case per refused action kind.
fn every_edit_that_writes_a_hidden_layer_is_refused_and_others_are_not() {
    let (_temporary, mut app) = delete_application(|_| {});
    let expected = super::fixtures::revision(&app.session);
    let (plane, layer) = ("main".to_owned(), 0);
    let stamp = vec![tilewright_editor_ui::stamp::StampObject {
        proto: "stone".into(),
        offset: [0, 0],
        look: None,
    }];
    let refused_on = |grid_or_layer: &str| hidden_refusal(grid_or_layer);
    toggle(&mut app, "floor");
    toggle(&mut app, "item");
    for (action, layer_name) in [
        (
            Action::Place {
                plane: plane.clone(),
                layer,
                x: 6,
                y: 1,
                proto: "bush".into(),
                facing: None,
                look: None,
                expected,
            },
            "item",
        ),
        (
            Action::PlaceObjects {
                plane: plane.clone(),
                layer,
                x: 6,
                y: 1,
                objects: stamp.clone(),
                expected,
            },
            "item",
        ),
        (
            Action::Paint {
                plane: plane.clone(),
                layer,
                grid: "floor".into(),
                x: 1,
                y: 1,
                proto: Some("sand".into()),
                expected,
            },
            "floor",
        ),
        (
            Action::PaintStroke {
                plane: plane.clone(),
                layer,
                grid: "floor".into(),
                cells: vec![[1, 1], [2, 1]],
                proto: Some("sand".into()),
                by_terrain: false,
                expected,
            },
            "floor",
        ),
        (
            Action::FillTerrain {
                plane: plane.clone(),
                layer,
                grid: "floor".into(),
                x: 1,
                y: 1,
                proto: Some("sand".into()),
                contiguous: true,
                by_terrain: false,
                expected,
            },
            "floor",
        ),
        (
            Action::ScatterTerrain {
                plane: plane.clone(),
                layer,
                grid: "floor".into(),
                cells: vec![[1, 1]],
                palette: "speckle".into(),
                seed: 1,
                expected,
            },
            "floor",
        ),
    ] {
        assert_eq!(
            app.action(action.clone()),
            Err(refused_on(layer_name)),
            "{action:?}"
        );
    }
    assert_eq!(app.session.history().depths(), (0, 0));
    // Heights and zones write no render layer.
    let zones = app.action(Action::PaintZones {
        plane,
        layer,
        cells: vec![[1, 1]],
        zone: None,
        expected: super::fixtures::revision(&app.session),
    });
    assert_ne!(zones, Err(refused_on("floor")));
}

/// The sample with a fourth render layer, `sys`, after `item`: `marker_1`
/// on (3, 2) moves to it, and that tile also holds `stone_1` on `item` and
/// `lamp_1` on `sys`, whose prototype the catalog no longer grants.
fn with_sys(root: &Path) {
    use super::fixtures::edit_json;
    edit_json(root, "profile/profile.jsonc", |profile| {
        profile["render_layers"]
            .as_array_mut()
            .unwrap()
            .push("sys".into());
    });
    edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
        let objects = chunk["objects"].as_array_mut().unwrap();
        objects[0]["layer"] = "sys".into();
        objects.push(
            serde_json::json!({"uid": "stone_1", "at": [3, 2], "proto": "stone", "layer": "item"}),
        );
        objects.push(
            serde_json::json!({"uid": "lamp_1", "at": [3, 2], "proto": "lamp", "layer": "sys"}),
        );
    });
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["editing"]["objects"]
            .as_array_mut()
            .unwrap()
            .retain(|grant| grant["proto"] != "lamp");
    });
}

#[test]
fn an_area_erase_leaves_the_objects_of_hidden_layers_and_says_so() {
    let (_temporary, mut app) = delete_application(with_sys);
    toggle(&mut app, "sys");
    assert_eq!(app.skip_layers(), Some(vec!["sys".to_owned()]));
    let expected = super::fixtures::revision(&app.session);
    // The preview and the release share one plan: stone_1 goes; marker_1
    // (granted, on the hidden layer) and lamp_1 (not granted, which
    // counts first) stay.
    let plan = app
        .session
        .remove_objects_changes(
            "main",
            0,
            &[[3, 2]],
            (None, Some(&["sys".to_owned()])),
            expected,
        )
        .unwrap();
    assert_eq!(plan.removals.len(), 1);
    assert_eq!(plan.removals[0].uid.as_deref(), Some("stone_1"));
    assert_eq!((plan.hidden, plan.ungranted), (1, 1));
    // The drag's status line counts them.
    app.control(Control::Place).unwrap();
    app.control(Control::EraseObjects).unwrap();
    app.tools
        .set_brush(tilewright_editor_ui::brush::Brush::default());
    super::acknowledge_ui(&mut app);
    super::sculpt_mode::drag(&mut app, [3, 2], &[]);
    let status = app.status_label();
    assert!(
        status.contains("1 to remove") || status.contains("1 object to remove"),
        "{status}"
    );
    assert!(
        status.contains(", 1 not granted stays, 1 on a hidden layer stays;"),
        "{status}"
    );
    assert_eq!(app.area_erase_frame().unwrap()["hidden"], 1);
    super::sculpt_mode::release(&mut app, [3, 2]).unwrap();
    assert_eq!(app.session.history().depths(), (1, 0));
    let world = app.session.world();
    assert!(world.object("stone_1").is_none());
    assert!(world.object("marker_1").is_some());
    assert!(world.object("lamp_1").is_some());
    assert!(
        app.session
            .notes()
            .iter()
            .any(|note| note == "1 object on a skipped layer stays: skip_layers names its layer."),
        "{:?}",
        app.session.notes()
    );
    // Only hidden objects left: nothing to remove, and the refusal says why.
    let refused = app
        .action(Action::RemoveObjects {
            plane: "main".into(),
            layer: 0,
            cells: vec![[3, 2]],
            protos: Some(vec!["marker".into()]),
            skip_layers: None,
            expected: super::fixtures::revision(&app.session),
        })
        .unwrap_err();
    // The desktop filled in its hidden layers.
    assert!(
        refused.ends_with("; 1 object on a skipped layer stays"),
        "{refused}"
    );
    assert_eq!(app.session.history().depths(), (1, 0));
}

#[test]
fn a_copy_leaves_the_objects_of_hidden_layers_out_and_says_so() {
    let (_temporary, mut app) = delete_application(with_sys);
    // lamp_1 is not granted, so a copy holding it would be refused; with
    // sys hidden it is left out, with marker_1.
    toggle(&mut app, "sys");
    app.control(Control::Place).unwrap();
    super::capture::copy(&mut app, [0, 0], [7, 5]);
    let copy = app.tools.copy_choice().unwrap();
    assert_eq!(copy.hidden(), 2);
    assert!(
        copy.objects()
            .iter()
            .all(|object| object.offset != [3, 2] || object.proto == "stone")
    );
    assert!(
        app.status_label()
            .ends_with("Esc drops it. 2 objects on hidden layers left out."),
        "{}",
        app.status_label()
    );
}

#[test]
fn a_stamp_with_a_member_on_a_hidden_layer_says_so_before_the_click() {
    let (_temporary, mut app) = delete_application(|root| {
        super::fixtures::edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["stamps"] = serde_json::json!([
                {"name": "pair", "objects": [
                    {"proto": "marker", "offset": [0, 0]},
                    {"proto": "stone", "offset": [1, 0]}]},
            ]);
        });
    });
    app.control(Control::Place).unwrap();
    app.control(Control::StampPalette("pair".into())).unwrap();
    assert!(
        app.status_label()
            .starts_with("Ready. Click a tile to stamp pair"),
        "{}",
        app.status_label()
    );
    app.control(Control::LayerVisibility("item".into()))
        .unwrap();
    app.view_note = None;
    assert_eq!(
        app.status_label(),
        "Layer item is hidden: show it in the Layers list to stamp pair."
    );
    super::acknowledge_ui(&mut app);
    let tile = cell_pixel(&mut app, 5, 1);
    assert_eq!(
        crate::prototype::native_pointer(&mut app, tile, BRUSH_WINDOW, BRUSH_WINDOW),
        Err(hidden_refusal("item"))
    );
    assert_eq!(app.session.history().depths(), (0, 0));
}

#[test]
fn a_road_on_a_hidden_ground_layer_is_refused() {
    let (_temporary, mut app) = delete_application(|root| {
        super::fixtures::edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["road_styles"] = serde_json::json!([
                {"name": "trail", "grid": "floor", "center": {"value": "sand"}, "radius": 1},
            ]);
        });
    });
    let road = |app: &Application| Action::DrawRoad {
        plane: "main".into(),
        layer: 0,
        points: vec![[1, 1], [4, 1]],
        heights: None,
        style: "trail".into(),
        radius: None,
        seed: None,
        check_walkable: false,
        by_terrain: false,
        expected: super::fixtures::revision(&app.session),
    };
    app.control(Control::LayerVisibility("floor".into()))
        .unwrap();
    assert_eq!(app.action(road(&app)), Err(hidden_refusal("floor")));
    assert_eq!(app.session.history().depths(), (0, 0));
    // Shown, the same road is drawn.
    app.control(Control::LayerVisibility("floor".into()))
        .unwrap();
    app.action(road(&app)).unwrap();
    assert_eq!(app.session.history().depths(), (1, 0));
}

#[test]
fn terrain_mode_on_a_hidden_grid_says_so_before_a_stroke_and_refuses_it() {
    let (_temporary, mut app) = super::transition_preview::terrain_application(|_| {}, "sand");
    app.control(Control::LayerVisibility("floor".into()))
        .unwrap();
    app.view_note = None;
    assert_eq!(
        app.status_label(),
        "Layer floor is hidden: show it in the Layers list to paint it."
    );
    super::acknowledge_ui(&mut app);
    super::sculpt_mode::drag(&mut app, [3, 1], &[[3, 2]]);
    assert_eq!(
        super::sculpt_mode::release(&mut app, [3, 2]),
        Err(hidden_refusal("floor"))
    );
    assert_eq!(app.session.history().depths(), (0, 0));
}

#[test]
fn derived_tiles_of_a_hidden_layer_get_no_ghost() {
    use crate::prototype::transition_view::transition_ghosts;
    let cells = [[3, 1], [3, 2], [3, 3]];
    // Shown: the stroke's derived edge tiles are ghosted.
    let (_temporary, mut app) = super::transition_preview::terrain_application(|_| {}, "sand");
    super::acknowledge_ui(&mut app);
    super::sculpt_mode::drag(&mut app, cells[0], &cells[1..]);
    let shown = transition_ghosts(&app).len();
    assert!(shown > 0);
    let marks = app.transition_plan().unwrap().marks.len();
    // Hidden: the same stroke ghosts nothing, and its marks stay.
    let (_temporary, mut app) = super::transition_preview::terrain_application(|_| {}, "sand");
    app.control(Control::LayerVisibility("edge".into()))
        .unwrap();
    super::acknowledge_ui(&mut app);
    super::sculpt_mode::drag(&mut app, cells[0], &cells[1..]);
    assert!(transition_ghosts(&app).is_empty());
    assert_eq!(app.transition_plan().unwrap().marks.len(), marks);
}

#[test]
fn hidden_layers_never_let_an_undrawable_change_be_saved() {
    use super::height_steps::{STEEP_HIGH, steep};
    let (_person, mut app) = super::fixtures::person_application(steep);
    let high: Vec<[i64; 2]> = (1..4_i64)
        .flat_map(|x| (1..4_i64).map(move |y| [x, y]))
        .filter(|&[x, y]| {
            STEEP_HIGH[usize::try_from(y - 1).unwrap()][usize::try_from(x - 1).unwrap()] == 1
        })
        .collect();
    app.view.camera.zoom = 8.0;
    app.rebuild().unwrap();
    for layer in ["floor", "edge", "item"] {
        app.control(Control::LayerVisibility(layer.into())).unwrap();
    }
    let error = app
        .action(Action::AdjustHeights {
            plane: "main".into(),
            layer: 0,
            cells: high,
            amount: 512,
            walkable: false,
            expected: super::fixtures::revision(&app.session),
        })
        .unwrap_err();
    assert!(
        error.starts_with(crate::prototype::UNDRAWABLE_CHANGE),
        "{error}"
    );
    assert_eq!(app.session.history().depths(), (0, 0));
    assert!(app.recovery.records().is_empty());
}

#[test]
fn a_layer_that_cannot_be_drawn_when_shown_stays_hidden() {
    use super::height_steps::{STEEP_HIGH, steep};
    let (_person, mut app) = super::fixtures::person_application(steep);
    let high: Vec<[i64; 2]> = (1..4_i64)
        .flat_map(|x| (1..4_i64).map(move |y| [x, y]))
        .filter(|&[x, y]| {
            STEEP_HIGH[usize::try_from(y - 1).unwrap()][usize::try_from(x - 1).unwrap()] == 1
        })
        .collect();
    // Saved at zoom 1, where it is drawn; zoom 8 cannot draw its ground.
    app.action(Action::AdjustHeights {
        plane: "main".into(),
        layer: 0,
        cells: high,
        amount: 512,
        walkable: false,
        expected: super::fixtures::revision(&app.session),
    })
    .unwrap();
    for layer in ["floor", "edge", "item"] {
        app.control(Control::LayerVisibility(layer.into())).unwrap();
    }
    app.view.camera.zoom = 8.0;
    app.rebuild().unwrap();
    let frame = app.prepared.reference_frame().unwrap();
    let refused = app
        .control(Control::LayerVisibility("floor".into()))
        .unwrap_err();
    assert!(
        refused.starts_with("Layer floor stays hidden: the view cannot be drawn with it shown."),
        "{refused}"
    );
    assert!(app.view.hidden_layers.contains("floor"));
    assert!(app.blocked.is_none());
    assert_eq!(app.prepared.reference_frame().unwrap(), frame);
}

#[test]
fn a_toggle_keeps_an_open_draft_and_portal_step() {
    let (_temporary, mut app) = delete_application(|_| {});
    app.select_object("gate_west").unwrap();
    app.control(Control::PortalPick).unwrap();
    assert!(app.tools.portal_picking());
    app.control(Control::LayerVisibility("edge".into()))
        .unwrap();
    assert!(app.tools.portal_picking());
    app.control(Control::LayerVisibility("edge".into()))
        .unwrap();
    app.control(Control::CancelDraft).unwrap();
    app.select_object("marker_1").unwrap();
    app.control(Control::Field("label".into())).unwrap();
    assert_eq!(app.tools.draft_text(), Some("Trail marker"));
    app.control(Control::LayerVisibility("floor".into()))
        .unwrap();
    assert_eq!(app.tools.draft_text(), Some("Trail marker"));
    // Hiding the selected object's own layer clears it, and with it the
    // draft.
    app.control(Control::LayerVisibility("item".into()))
        .unwrap();
    assert_eq!(app.session.selection(), None);
    assert_eq!(app.tools.draft_text(), None);
}

#[test]
fn portal_badges_leave_out_objects_of_hidden_layers() {
    let (_temporary, mut app) = delete_application(|_| {});
    assert!(!app.anchor_view().portal_tiles.is_empty());
    app.control(Control::LayerVisibility("item".into()))
        .unwrap();
    assert!(app.anchor_view().portal_tiles.is_empty());
    // Anchors are not objects: their badges stay.
    let anchors = app.anchor_view().anchor_tiles.clone();
    app.control(Control::LayerVisibility("item".into()))
        .unwrap();
    assert_eq!(app.anchor_view().anchor_tiles, anchors);
    assert!(!app.anchor_view().portal_tiles.is_empty());
}

#[test]
fn an_undo_that_changes_a_hidden_layer_says_so() {
    let (_temporary, mut app) = delete_application(|_| {});
    app.session
        .set_uid_source(Box::new(tilewright_editor_ui::uid::SeededUidSource::new(7)));
    app.action(Action::Place {
        plane: "main".into(),
        layer: 0,
        x: 6,
        y: 1,
        proto: "stone".into(),
        facing: None,
        look: None,
        expected: super::fixtures::revision(&app.session),
    })
    .unwrap();
    assert!(!app.status_label().ends_with(HIDDEN_CHANGED));
    app.control(Control::LayerVisibility("item".into()))
        .unwrap();
    app.action(Action::Undo).unwrap();
    assert!(
        app.status_label().ends_with(HIDDEN_CHANGED),
        "{}",
        app.status_label()
    );
    // It stays through a selection, as the saved status does.
    app.action(Action::ClearSelection).unwrap();
    assert!(app.status_label().ends_with(HIDDEN_CHANGED));
    app.action(Action::Redo).unwrap();
    assert!(app.status_label().ends_with(HIDDEN_CHANGED));
    // An Undo of a change to shown layers only says nothing more.
    app.control(Control::LayerVisibility("item".into()))
        .unwrap();
    app.control(Control::LayerVisibility("edge".into()))
        .unwrap();
    app.action(Action::Undo).unwrap();
    assert!(!app.status_label().ends_with(HIDDEN_CHANGED));
}

#[test]
fn a_recorded_erase_names_its_skipped_layers_and_replays_the_same_anywhere() {
    let (_temporary, mut app) = delete_application(with_sys);
    toggle(&mut app, "sys");
    app.control(Control::Place).unwrap();
    app.control(Control::EraseObjects).unwrap();
    app.tools
        .set_brush(tilewright_editor_ui::brush::Brush::default());
    super::acknowledge_ui(&mut app);
    super::sculpt_mode::drag(&mut app, [3, 2], &[]);
    super::sculpt_mode::release(&mut app, [3, 2]).unwrap();
    let recorded = app
        .session
        .applied_steps()
        .last()
        .and_then(|step| step.origin)
        .map(|origin| origin.action().clone())
        .unwrap();
    let Action::RemoveObjects {
        ref skip_layers, ..
    } = recorded
    else {
        panic!("not a removal: {recorded:?}");
    };
    assert_eq!(skip_layers.as_deref(), Some(&["sys".to_owned()][..]));
    let sealed = super::fixtures::saved(&app.session).to_owned();
    // A fresh session that hides nothing, given the recorded action,
    // removes exactly the same objects.
    let (_fresh, mut fresh) = delete_application(with_sys);
    assert!(fresh.view.hidden_layers.is_empty());
    fresh.action(recorded).unwrap();
    assert_eq!(super::fixtures::saved(&fresh.session), sealed);
    assert!(fresh.session.world().object("marker_1").is_some());
    assert!(fresh.session.world().object("stone_1").is_none());
}

#[test]
fn an_erase_plan_cached_before_a_toggle_is_not_reused_after_it() {
    let (_temporary, mut app) = delete_application(with_sys);
    app.control(Control::Place).unwrap();
    app.control(Control::EraseObjects).unwrap();
    app.tools
        .set_brush(tilewright_editor_ui::brush::Brush::default());
    let drag = |app: &mut Application| {
        super::acknowledge_ui(app);
        super::sculpt_mode::drag(app, [3, 2], &[]);
        app.area_erase_frame().unwrap()
    };
    // Shown: marker_1 and stone_1 go, the ungranted lamp stays.
    let shown = drag(&mut app);
    assert_eq!(shown["removes"], 2);
    assert!(shown.get("hidden").is_none());
    route(&mut app, &key(Keycode::Escape)).unwrap();
    assert!(app.tools.area_erase().is_none());
    // Hidden: the same cells, a new plan.
    app.control(Control::LayerVisibility("sys".into())).unwrap();
    let hidden = drag(&mut app);
    assert_eq!(hidden["removes"], 1);
    assert_eq!(hidden["hidden"], 1);
}

#[test]
fn an_undo_in_terrain_mode_on_a_hidden_grid_says_it_changed_it() {
    let (_temporary, mut app) = super::transition_preview::terrain_application(|_| {}, "sand");
    super::acknowledge_ui(&mut app);
    super::sculpt_mode::drag(&mut app, [1, 1], &[[2, 1]]);
    super::sculpt_mode::release(&mut app, [2, 1]).unwrap();
    assert_eq!(app.session.history().depths(), (1, 0));
    app.control(Control::LayerVisibility("floor".into()))
        .unwrap();
    app.action(Action::Undo).unwrap();
    assert!(
        app.status_label().ends_with(HIDDEN_CHANGED),
        "{}",
        app.status_label()
    );
    // A toggle forgets it: the note was about the layers as they were.
    app.control(Control::LayerVisibility("edge".into()))
        .unwrap();
    assert!(!app.layers.changed);
}

#[test]
fn an_erase_whose_skip_list_leaves_out_a_hidden_layer_is_refused() {
    let (_temporary, mut app) = delete_application(with_sys);
    toggle(&mut app, "sys");
    toggle(&mut app, "edge");
    let erase = |app: &Application, skip: Option<Vec<String>>| Action::RemoveObjects {
        plane: "main".into(),
        layer: 0,
        cells: vec![[3, 2]],
        protos: None,
        skip_layers: skip,
        expected: super::fixtures::revision(&app.session),
    };
    // A list without sys, which the view hides, is refused naming it.
    assert_eq!(
        app.action(erase(&app, Some(vec!["edge".into()]))),
        Err(hidden_refusal("sys"))
    );
    assert_eq!(app.session.history().depths(), (0, 0));
    // A superset of the hidden layers is taken as given: skipping item too
    // leaves nothing granted to remove, the engine's change.none.
    let more = app
        .action(erase(
            &app,
            Some(vec!["edge".into(), "item".into(), "sys".into()]),
        ))
        .unwrap_err();
    assert!(more.contains("changes nothing"), "{more}");
    assert_eq!(app.session.history().depths(), (0, 0));
    app.action(erase(&app, Some(vec!["edge".into(), "sys".into()])))
        .unwrap();
    assert_eq!(app.session.history().depths(), (1, 0));
    assert!(app.session.world().object("marker_1").is_some());
}

#[test]
fn terrain_mode_judges_a_road_style_by_its_own_grid() {
    use tilewright_editor_ui::tools::TerrainRule;
    let (_temporary, mut app) = delete_application(|root| {
        super::fixtures::edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["road_styles"] = serde_json::json!([
                {"name": "trail", "grid": "floor", "center": {"value": "sand"}, "radius": 1},
            ]);
        });
    });
    app.control(Control::Terrain).unwrap();
    app.control(Control::TerrainRule(TerrainRule::Road))
        .unwrap();
    app.control(Control::RoadStyle("trail".into())).unwrap();
    // The view's grid set apart from the style's, so the two disagree.
    app.view.grid = Some("edge".into());
    let refusal = "Layer floor is hidden: show it in the Layers list to paint it.";
    // The style's grid hidden: refused, though the view's grid is shown.
    app.control(Control::LayerVisibility("floor".into()))
        .unwrap();
    app.view_note = None;
    assert_eq!(app.status_label(), refusal);
    // The view's grid hidden, the style's shown: not refused.
    app.control(Control::LayerVisibility("floor".into()))
        .unwrap();
    app.control(Control::LayerVisibility("edge".into()))
        .unwrap();
    app.view_note = None;
    assert!(
        !app.status_label().contains("is hidden"),
        "{}",
        app.status_label()
    );
}
