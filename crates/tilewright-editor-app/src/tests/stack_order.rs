// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Draw-order editing in the desktop (ADR 0024): the inspector's order rows
//! and keys, through real pointer and key events on the CPU scene path, on
//! the pile of the stack tests with a floor plate under it.
#![allow(clippy::float_cmp)] // The same pixel, worked out twice.
use super::fixtures::edit_json;
use super::stack::{listed, object, pile, pile_pixel, press, selected};
use super::{acknowledge_ui, delete_application, widget_point};
use crate::prototype::{Application, native_key};
use crate::workspace_ui::{Control, WorkspaceUi};
use sdl3::keyboard::Keycode;
use serde_json::json;
use std::{fs, path::Path};
use tilewright_editor_ui::stack_order::StackMove;

const CHUNK: &str = "world/planes/main/layers/0/0_0.jsonc";

/// The order rows as laid out: their words and whether each is live.
fn rows(app: &Application) -> Vec<(String, bool)> {
    let widgets = &app.ui.widgets;
    let head = widgets.iter().position(|widget| {
        widget.text.starts_with("Order: ") || widget.control == Some(Control::SubLayer)
    });
    head.map_or_else(Vec::new, |head| {
        widgets[head..]
            .iter()
            .take_while(|widget| {
                widget.text.starts_with("Order: ")
                    || matches!(widget.control, Some(Control::Order(_) | Control::SubLayer))
            })
            .map(|widget| (widget.text.clone(), widget.enabled))
            .collect()
    })
}

fn row(text: &str, enabled: bool) -> (String, bool) {
    (text.to_owned(), enabled)
}

fn key(app: &mut Application, key: Keycode) -> Result<(), String> {
    acknowledge_ui(app);
    let result = native_key(app, key);
    app.refresh_ui();
    result
}

fn select(app: &mut Application, uid: &str) {
    app.control(Control::StackEntry(object(uid))).unwrap();
    app.refresh_ui();
}

#[test]
fn a_press_moves_the_object_one_place_and_the_list_shows_it() {
    let (temporary, mut app) = delete_application(pile);
    let chunk = temporary.path().join(CHUNK);
    let original = fs::read(&chunk).unwrap();
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    select(&mut app, "crate_a");
    assert_eq!(
        rows(&app),
        [
            row("Order: 2 of 2 from the top", true),
            row("Order up  PgUp", true),
            row("Below it: no object on this tile", false),
            row("Order to top  Home", true),
            row("At the bottom of its sub-layer", false),
            row("Edit sub-layer: 0", true),
        ]
    );
    let up = widget_point(&mut app, &Control::Order(StackMove::Up));
    press(&mut app, up).unwrap();
    assert_eq!(
        listed(&app)[..4],
        ["lamp_1", "bush_1", "crate_a", "crate_b"]
    );
    // Still selected, at the same rows, one saved edit.
    assert_eq!(selected(&app), "crate_a");
    assert_eq!(app.session.history().depths(), (1, 0));
    assert_eq!(app.recovery.records().len(), 1);
    assert_eq!(rows(&app)[0].0, "Order: 1 of 2 from the top");
    assert_eq!(rows(&app)[1], row("Above it: sub-layer 1", false));
    assert_eq!(rows(&app)[3], row("At the top of its sub-layer", false));
    assert_eq!(
        widget_point(&mut app, &Control::Order(StackMove::Up)),
        up,
        "the rows stay under the pointer"
    );
    // A press on the disabled row does nothing.
    press(&mut app, up).ok();
    assert_eq!(app.session.history().depths(), (1, 0));
    // The stack changed, so the next click starts at the top.
    press(&mut app, point).unwrap();
    assert_eq!(selected(&app), "lamp_1");
    // Undo gives the bytes and the picture back.
    select(&mut app, "crate_a");
    key(&mut app, Keycode::Z).unwrap();
    assert_eq!(fs::read(&chunk).unwrap(), original);
    assert_eq!(
        listed(&app)[..4],
        ["lamp_1", "bush_1", "crate_b", "crate_a"]
    );
    assert_eq!(selected(&app), "crate_a");
}

#[test]
fn the_picture_follows_the_order_and_its_undo() {
    // A bush and a crate in one group, so that swapping them shows.
    let (_temporary, mut app) = delete_application(|root: &Path| {
        pile(root);
        edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
            for object in chunk["objects"].as_array_mut().unwrap() {
                if object["uid"] == json!("bush_1") {
                    object["sub_layer"] = json!(0);
                }
            }
        });
    });
    // The World's own picks, which the art drawn on top decides.
    let picks = |app: &Application| {
        let mask = app.prepared.mask(app.view.frame_revision, false).unwrap();
        let art = app.prepared.quads_of(&object("crate_b"));
        let art = app.prepared.silhouette(&art).unwrap().unwrap();
        let mut picks = Vec::new();
        for y in art.top..art.top + art.height {
            for x in art.left..art.left + art.width {
                picks.push(mask.pick(x, y).unwrap());
            }
        }
        picks
    };
    let of = |picks: &[Option<_>], uid| {
        let uid = Some(object(uid));
        picks.iter().filter(|pick| **pick == uid).count()
    };
    let before = picks(&app);
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    select(&mut app, "bush_1");
    key(&mut app, Keycode::PageDown).unwrap();
    let after = picks(&app);
    assert!(of(&after, "crate_b") > of(&before, "crate_b"));
    assert!(of(&after, "bush_1") < of(&before, "bush_1"));
    key(&mut app, Keycode::Z).unwrap();
    assert_eq!(picks(&app), before);
}

#[test]
fn the_keys_order_the_selection_in_every_mode_and_a_refusal_says_why() {
    let (_temporary, mut app) = delete_application(pile);
    let error = key(&mut app, Keycode::PageUp).unwrap_err();
    assert!(error.contains("Select an object"), "{error}");
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    select(&mut app, "crate_a");
    let crates = |app: &Application| -> Vec<String> {
        let names = listed(app);
        names
            .into_iter()
            .filter(|uid| uid.starts_with("crate"))
            .collect()
    };
    for (pressed, first) in [
        (Keycode::PageUp, "crate_a"),
        (Keycode::PageDown, "crate_b"),
        (Keycode::Home, "crate_a"),
        (Keycode::End, "crate_b"),
    ] {
        key(&mut app, pressed).unwrap();
        assert_eq!(crates(&app)[0], first, "{pressed:?}");
        assert_eq!(selected(&app), "crate_a");
    }
    assert_eq!(app.session.history().depths(), (4, 0));
    let error = key(&mut app, Keycode::End).unwrap_err();
    assert!(
        error.ends_with("Below it: no object on this tile"),
        "{error}"
    );
    // The selection is kept in Move mode, and the keys with it.
    app.control(Control::Move).unwrap();
    key(&mut app, Keycode::Home).unwrap();
    let error = key(&mut app, Keycode::PageUp).unwrap_err();
    assert!(error.ends_with("Above it: sub-layer 1"), "{error}");
    assert_eq!(app.session.history().depths(), (5, 0));
}

#[test]
fn the_sub_layer_is_typed_and_a_text_draft_keeps_the_keys() {
    let (temporary, mut app) = delete_application(pile);
    let chunk = temporary.path().join(CHUNK);
    let original = fs::read(&chunk).unwrap();
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    select(&mut app, "crate_a");
    let at = widget_point(&mut app, &Control::SubLayer);
    press(&mut app, at).unwrap();
    assert_eq!(app.tools.draft_text(), Some("0"));
    assert!(
        app.ui
            .widgets
            .iter()
            .any(|widget| widget.text == "-32768 to 32767; Enter applies")
    );
    // The draft owns the order keys.
    key(&mut app, Keycode::PageUp).unwrap();
    key(&mut app, Keycode::End).unwrap();
    assert_eq!(app.session.history().depths(), (0, 0));
    // Out of range, or not a whole number: refused, and the text stays.
    for text in ["32768", "-32769", "1.5", "front"] {
        app.tools.select_all().unwrap();
        app.tools.input(text).unwrap();
        app.refresh_ui();
        let error = key(&mut app, Keycode::Return).unwrap_err();
        assert!(error.contains("from -32768 to 32767"), "{text}: {error}");
        assert_eq!(app.tools.draft_text(), Some(text));
    }
    app.tools.select_all().unwrap();
    app.tools.input("7").unwrap();
    app.refresh_ui();
    key(&mut app, Keycode::Return).unwrap();
    assert_eq!(app.tools.draft_text(), None);
    // Over the lamp's and the bush's sub-layers now: in front of the bush.
    let names = listed(&app);
    let place = |uid: &str| names.iter().position(|name| name == uid);
    assert!(place("crate_a") < place("bush_1"), "{names:?}");
    assert_eq!(selected(&app), "crate_a");
    assert_eq!(rows(&app).last().unwrap(), &row("Edit sub-layer: 7", true));
    assert_eq!(app.session.history().depths(), (1, 0));
    key(&mut app, Keycode::Z).unwrap();
    assert_eq!(fs::read(&chunk).unwrap(), original);
}

#[test]
fn a_type_without_the_grant_shows_its_place_and_no_moves() {
    let (_temporary, mut app) = delete_application(|root: &Path| {
        pile(root);
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["objects"]
                .as_array_mut()
                .unwrap()
                .retain(|grant| grant["proto"] != json!("crate"));
        });
    });
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    select(&mut app, "crate_b");
    assert_eq!(
        rows(&app),
        [
            row("Order: 1 of 2 from the top", true),
            row("Sub-layer: 0", false),
        ]
    );
    for control in [Control::Order(StackMove::Down), Control::SubLayer] {
        let error = app.control(control).unwrap_err();
        assert!(
            error.contains("does not allow changing the order"),
            "{error}"
        );
    }
    assert_eq!(app.session.history().depths(), (0, 0));
}

#[test]
fn an_object_alone_has_no_moves_it_cannot_make() {
    let (_temporary, mut app) = delete_application(pile);
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    // The lamp is alone on its tile; the bush alone on its sub-layer.
    assert_eq!(rows(&app), [row("Edit sub-layer: 0", true)]);
    select(&mut app, "bush_1");
    let alone = [
        row("Order: 1 of 1 from the top", true),
        row("Above it: no object on this tile", false),
        row("Below it: sub-layer 0", false),
        row("Edit sub-layer: 1", true),
    ];
    assert_eq!(rows(&app), alone);
    // The rows show where the list does; the keys work in every mode.
    app.control(Control::Move).unwrap();
    app.refresh_ui();
    assert_eq!(rows(&app), alone);
    app.control(Control::Place).unwrap();
    app.refresh_ui();
    assert_eq!(rows(&app), []);
    let error = key(&mut app, Keycode::PageDown).unwrap_err();
    assert!(error.ends_with("Below it: sub-layer 0"), "{error}");
}

#[test]
fn the_rows_fit_beside_a_full_list_at_1280_by_800() {
    let (_temporary, mut app) = delete_application(pile);
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    select(&mut app, "crate_a");
    app.ui = WorkspaceUi::new((1280, 800), (1280, 800));
    app.refresh_ui();
    let shown = app
        .ui
        .widgets
        .iter()
        .filter(|widget| matches!(widget.control, Some(Control::StackEntry(_))))
        .count();
    assert_eq!(shown, listed(&app).len().min(6));
    assert_eq!(rows(&app).len(), 6);
}

#[test]
fn an_object_of_several_tiles_is_ordered_among_those_the_renderer_sorts_alike() {
    // The crates cover 2 x 2 tiles from (5, 3), in the bush's group.
    let (_temporary, mut app) = delete_application(|root: &Path| {
        pile(root);
        edit_json(root, "preview.jsonc", |catalog| {
            for entry in catalog["prototypes"].as_array_mut().unwrap() {
                if entry["proto"] == "crate" {
                    entry["footprint"] = json!([2, 2]);
                }
            }
        });
        edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
            for object in chunk["objects"].as_array_mut().unwrap() {
                if object["uid"] == json!("bush_1") {
                    object["sub_layer"] = json!(0);
                }
            }
        });
    });
    let art = app.prepared.quads_of(&object("crate_a"));
    let art = app.prepared.silhouette(&art).unwrap().unwrap();
    #[allow(clippy::cast_precision_loss)]
    let point = [
        (art.left + art.width / 2) as f32,
        (art.top + art.height / 2) as f32,
    ];
    press(&mut app, point).unwrap();
    let crates = |app: &Application| -> Vec<String> {
        let names = listed(app);
        names
            .into_iter()
            .filter(|uid| uid.starts_with("crate"))
            .collect()
    };
    assert_eq!(crates(&app), ["crate_b", "crate_a"]);
    select(&mut app, "crate_b");
    assert_eq!(rows(&app)[0].0, "Order: 2 of 3 from the top");
    // Of one size: the picture follows.
    key(&mut app, Keycode::PageDown).unwrap();
    assert_eq!(crates(&app), ["crate_a", "crate_b"]);
    // Past the bush, whose footprint is smaller: the World's order changes,
    // the picture does not (ADR 0024, "Known limit").
    let before = listed(&app);
    key(&mut app, Keycode::Home).unwrap();
    assert_eq!(rows(&app)[0].0, "Order: 1 of 3 from the top");
    assert_eq!(crates(&app), ["crate_b", "crate_a"]);
    select(&mut app, "crate_a");
    assert_eq!(rows(&app)[0].0, "Order: 3 of 3 from the top");
    key(&mut app, Keycode::Home).unwrap();
    assert_eq!(listed(&app), before);
}
