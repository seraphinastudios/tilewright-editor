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
use crate::prototype::layers_view::{hidden_line, hidden_refusal};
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
    if !app.layers_listed {
        super::acknowledge_ui(app);
        let row = widget_point(app, &Control::LayerList);
        crate::prototype::native_pointer(app, row, BRUSH_WINDOW, BRUSH_WINDOW).unwrap();
        assert!(app.layers_listed);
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
    // One folded row, last in the sidebar; opened, it lists each render
    // layer in the profile's order.
    assert_eq!(
        sidebar_texts(&mut app).last().map(String::as_str),
        Some("Layers: all shown")
    );
    assert!(layer_rows(&mut app).is_empty());
    assert!(app.details_lines(1000).is_empty());
    app.control(Control::LayerList).unwrap();
    let texts = sidebar_texts(&mut app);
    assert_eq!(
        texts[texts.len() - 4..],
        [
            "Layers: all shown",
            "floor: shown",
            "edge: shown",
            "item: shown"
        ]
    );
    app.control(Control::LayerList).unwrap();
    assert!(!app.layers_listed);
    // While the Place palette filter narrows the palette the row is left
    // out, so the matches stay in view; it is back once the filter clears.
    app.control(Control::Place).unwrap();
    app.control(Control::PaletteFilter).unwrap();
    app.tools.input("lamp").unwrap();
    assert!(
        !sidebar_texts(&mut app)
            .iter()
            .any(|text| text.starts_with("Layers"))
    );
    app.tools.clear_filter();
    app.control(Control::Select).unwrap();
    assert_eq!(
        sidebar_texts(&mut app).last().map(String::as_str),
        Some("Layers: all shown")
    );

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
    assert_eq!(
        app.details_lines(1000),
        [hidden_line(&app.view.hidden_layers)]
    );
    assert_eq!(
        hidden_line(&app.view.hidden_layers),
        "Hidden layers, not drawn or picked: item. The Layers row lists them to show."
    );
    // Folded, the row counts them.
    app.control(Control::LayerList).unwrap();
    assert_eq!(
        sidebar_texts(&mut app).last().map(String::as_str),
        Some("Layers: 1 of 3 hidden")
    );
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

    // A ground layer hides its terrain cells; two hidden layers are named
    // in the profile's order.
    toggle(&mut app, "item");
    toggle(&mut app, "floor");
    assert!(app.prepared.picks.values().all(|key| matches!(
        key,
        SelectionKey::Cell { grid, .. } if grid == "edge"
    )));
    assert_eq!(
        app.details_lines(1000),
        ["Hidden layers, not drawn or picked: floor, item. The Layers row lists them to show."]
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
        // marker_1 stands on (3, 2), on item.
        (
            Action::RemoveObjects {
                plane: plane.clone(),
                layer,
                cells: vec![[6, 1], [3, 2]],
                protos: None,
                expected,
            },
            "item",
        ),
    ] {
        assert_eq!(
            app.action(action.clone()),
            Err(refused_on(layer_name)),
            "{action:?}"
        );
    }
    assert_eq!(app.session.history().depths(), (0, 0));
    // An erase over tiles with no object of a hidden layer is not refused
    // for it, nor is an erase the filter keeps off the hidden objects.
    let empty = app.action(Action::RemoveObjects {
        plane: plane.clone(),
        layer,
        cells: vec![[6, 1]],
        protos: None,
        expected,
    });
    assert_ne!(empty, Err(refused_on("item")));
    let filtered = app.action(Action::RemoveObjects {
        plane: plane.clone(),
        layer,
        cells: vec![[3, 2]],
        protos: Some(vec!["stone".into()]),
        expected,
    });
    assert_ne!(filtered, Err(refused_on("item")));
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
