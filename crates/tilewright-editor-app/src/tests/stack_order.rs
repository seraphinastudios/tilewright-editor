// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Draw-order editing in the desktop (ADR 0024): the inspector's order rows
//! and keys, through real pointer and key events on the CPU scene path, on
//! the pile of the stack tests with a floor plate under it.
#![allow(clippy::float_cmp)] // The same pixel, worked out twice.
use super::fixtures::edit_json;
use super::stack::{listed, object, pile, pile_pixel, press, selected};
use super::{acknowledge_ui, delete_application, widget_point};
use crate::prototype::still_press::ROWS_MOVED;
use crate::prototype::{Application, native_input_event, native_key, native_pointer_event};
use crate::workspace_ui::{Control, Hit, WorkspaceUi};
use sdl3::event::Event;
use sdl3::keyboard::Keycode;
use sdl3::mouse::MouseButton;
use serde_json::json;
use std::{fs, path::Path};
use tilewright_editor_ui::Action;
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
    // In Move mode the rows are the same wherever the object is.
    app.control(Control::Move).unwrap();
    app.refresh_ui();
    let [order, up, down, sub_layer] = alone;
    let top = row("At the top of its sub-layer", false);
    let bottom = row("At the bottom of its sub-layer", false);
    assert_eq!(rows(&app), [order, up, down, top, bottom, sub_layer]);
    // The rows show where the list does; the keys work in every mode.
    app.control(Control::Place).unwrap();
    app.refresh_ui();
    assert_eq!(rows(&app), []);
    let error = key(&mut app, Keycode::PageDown).unwrap_err();
    assert!(error.ends_with("Below it: sub-layer 0"), "{error}");
}

/// One press of the left button, the `clicks`-th at that place, in `window`.
fn click(app: &mut Application, at: [f32; 2], clicks: u8, window: (u32, u32)) {
    tap(app, at, clicks, window).unwrap();
}

/// As `click`, with what the press says.
fn tap(app: &mut Application, at: [f32; 2], clicks: u8, window: (u32, u32)) -> Result<(), String> {
    acknowledge_ui(app);
    let event = Event::MouseButtonDown {
        timestamp: 0,
        window_id: 0,
        which: 0,
        mouse_btn: MouseButton::Left,
        clicks,
        x: at[0],
        y: at[1],
    };
    let result = native_pointer_event(app, &event, window, window, false);
    app.refresh_ui();
    result
}

#[test]
fn a_still_pointer_on_a_move_row_only_ever_moves() {
    // Over the two crates on (5, 3), from the tiles around it and from it.
    // The small window has its sidebar scrolled to the end, and the object
    // is selected with and without a click that lists what is under it.
    for (window, scroll) in [((1280, 800), 0), ((1280, 560), 99)] {
        for (start, delta) in [
            ([5, 1], [0, 1]),
            ([5, 2], [0, 1]),
            ([5, 3], [0, 1]),
            ([5, 5], [0, -1]),
            ([5, 4], [0, -1]),
            ([5, 3], [0, -1]),
            ([3, 3], [1, 0]),
            ([4, 3], [1, 0]),
            ([5, 3], [1, 0]),
            ([7, 3], [-1, 0]),
            ([6, 3], [-1, 0]),
            ([5, 3], [-1, 0]),
        ] {
            for listed in [false, true] {
                let (_temporary, mut app) = delete_application(|root: &Path| {
                    edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
                        let objects = chunk["objects"].as_array_mut().unwrap();
                        for (uid, at) in
                            [("crate_a", [5, 3]), ("crate_b", [5, 3]), ("crate_c", start)]
                        {
                            objects.push(json!({
                                "uid": uid, "at": at, "proto": "crate", "layer": "item"
                            }));
                        }
                    });
                });
                app.ui = WorkspaceUi::new(window, window);
                app.view.camera.height = window.1;
                app.rebuild().unwrap();
                if listed {
                    let art = app.prepared.quads_of(&object("crate_c"));
                    let art = app.prepared.silhouette(&art).unwrap().unwrap();
                    #[allow(clippy::cast_precision_loss)]
                    let middle = [
                        (art.left + art.width / 2) as f32,
                        (art.top + art.height / 2) as f32,
                    ];
                    click(&mut app, middle, 1, window);
                    assert!(app.listed_stack().is_some());
                } else {
                    let generation = app.view.frame_revision;
                    let key = object("crate_c");
                    app.action(Action::Select { generation, key }).unwrap();
                }
                assert_eq!(selected(&app), "crate_c");
                app.control(Control::Move).unwrap();
                app.sidebar_scroll = scroll;
                app.refresh_ui();
                let nudge = Control::Nudge(delta);
                // As near the end as still shows the row.
                let shown = |app: &Application| {
                    let mut widgets = app.ui.widgets.iter();
                    widgets.any(|widget| widget.control.as_ref() == Some(&nudge))
                };
                while !shown(&app) {
                    app.sidebar_scroll -= 1;
                    app.refresh_ui();
                }
                let pointer = widget_point(&mut app, &nudge);
                let mut at = start;
                for clicks in 1..=3 {
                    let label = format!("{window:?} {start:?} {delta:?} {listed} press {clicks}");
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let hit = app.ui.hit(pointer[0] as u32, pointer[1] as u32);
                    assert_eq!(hit, Hit::Control(nudge.clone()), "{label}");
                    let next = [at[0] + delta[0], at[1] + delta[1]];
                    // The map is 8 by 6 tiles.
                    if !(0..8).contains(&next[0]) || !(0..6).contains(&next[1]) {
                        break;
                    }
                    click(&mut app, pointer, clicks, window);
                    at = next;
                    let object = app.session.world().object("crate_c").unwrap();
                    assert_eq!(object.at.map(|at| at.map(i64::from)), Some(at), "{label}");
                    assert_eq!(app.session.history().depths(), (clicks.into(), 0));
                }
            }
        }
    }
}

#[test]
fn a_double_click_on_a_row_that_opens_a_draft_only_opens_it() {
    let window = (1280, 800);
    let mut opened = 0;
    for mode in [Control::Select, Control::Move] {
        for name in ["crate_a", "crate_b", "marker_1"] {
            let start = || {
                let (temporary, mut app) = delete_application(portal_pile);
                if name == "marker_1" {
                    let generation = app.view.frame_revision;
                    let key = object(name);
                    app.action(Action::Select { generation, key }).unwrap();
                } else {
                    let point = pile_pixel(&mut app);
                    press(&mut app, point).unwrap();
                    select(&mut app, name);
                }
                app.control(mode.clone()).unwrap();
                app.refresh_ui();
                (temporary, app)
            };
            let (_temporary, app) = start();
            let drafts = app.ui.widgets.iter().filter(|widget| {
                widget.enabled
                    && matches!(
                        widget.control,
                        Some(
                            Control::Coordinates
                                | Control::SubLayer
                                | Control::Field(_)
                                | Control::PortalLocation
                        )
                    )
            });
            for widget in drafts {
                for part in [4, widget.bounds.height / 2, widget.bounds.height - 4] {
                    let (_temporary, mut app) = start();
                    #[allow(clippy::cast_precision_loss)]
                    let at = [
                        (widget.bounds.x + widget.bounds.width / 2) as f32,
                        (widget.bounds.y + part) as f32,
                    ];
                    let label = format!("{mode:?} {name} {:?} {part}", widget.control);
                    click(&mut app, at, 1, window);
                    let Some(text) = app.tools.draft_text().map(str::to_owned) else {
                        // A field of choices or a check needs no text.
                        continue;
                    };
                    let again = tap(&mut app, at, 2, window);
                    assert!(again.is_ok() || again == refused(), "{label} {again:?}");
                    assert_eq!(app.tools.draft_text(), Some(text.as_str()), "{label}");
                    assert_eq!(app.session.history().depths(), (0, 0), "{label}");
                    opened += 1;
                }
            }
        }
    }
    assert!(opened >= 30, "{opened}");
}

#[test]
fn an_object_moved_in_a_long_list_stays_in_sight() {
    let (_temporary, mut app) = delete_application(|root: &Path| {
        pile(root);
        edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
            let objects = chunk["objects"].as_array_mut().unwrap();
            for index in 0..8 {
                objects.push(json!({
                    "uid": format!("more_{index}"), "at": [5, 3], "proto": "crate", "layer": "item"
                }));
            }
        });
    });
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    select(&mut app, "more_7");
    key(&mut app, Keycode::End).unwrap();
    let names = listed(&app);
    assert!(names.iter().position(|name| name == "more_7") > Some(9));
    let shown = |app: &Application| {
        let mut widgets = app.ui.widgets.iter();
        widgets.any(|widget| widget.control == Some(Control::StackEntry(object("more_7"))))
    };
    assert!(shown(&app));
    key(&mut app, Keycode::Home).unwrap();
    assert!(shown(&app));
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

const WINDOW: (u32, u32) = (1280, 800);

fn refused() -> Result<(), String> {
    Err(ROWS_MOVED.into())
}

/// Lets the catalog grant a portal to crates.
fn grant_portal(root: &Path) {
    edit_json(root, "preview.jsonc", |catalog| {
        for grant in catalog["editing"]["objects"].as_array_mut().unwrap() {
            if grant["proto"] == json!("crate") {
                grant["portal"] = json!(true);
            }
        }
    });
}

fn portal_pile(root: &Path) {
    pile(root);
    grant_portal(root);
}

/// The pile with `crate_a` chosen from the list, in this mode.
fn chosen(mode: &Control) -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = delete_application(pile);
    let point = pile_pixel(&mut app);
    press(&mut app, point).unwrap();
    select(&mut app, "crate_a");
    app.control(mode.clone()).unwrap();
    app.refresh_ui();
    (temporary, app)
}

/// `crate_a` at `start`, beside two crates on (5, 3), selected in Move mode.
fn beside(start: [i64; 2]) -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = delete_application(|root: &Path| {
        grant_portal(root);
        edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
            let objects = chunk["objects"].as_array_mut().unwrap();
            for (uid, at) in [("crate_x", [5, 3]), ("crate_a", start), ("crate_y", [5, 3])] {
                objects.push(json!({ "uid": uid, "at": at, "proto": "crate", "layer": "item" }));
            }
        });
    });
    app.control(Control::Move).unwrap();
    let art = app.prepared.quads_of(&object("crate_a"));
    let art = app.prepared.silhouette(&art).unwrap().unwrap();
    #[allow(clippy::cast_precision_loss)]
    let middle = [
        (art.left + art.width / 2) as f32,
        (art.top + art.height / 2) as f32,
    ];
    click(&mut app, middle, 1, WINDOW);
    assert_eq!(selected(&app), "crate_a");
    (temporary, app)
}

/// Each Move row with a start that brings the object onto (5, 3).
const ONTO: [([i64; 2], [i64; 2]); 4] = [
    ([5, 2], [0, 1]),
    ([5, 4], [0, -1]),
    ([4, 3], [1, 0]),
    ([6, 3], [-1, 0]),
];

/// The row under a press at `at`.
fn under(app: &Application, at: [f32; 2]) -> Hit {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    app.ui.hit(at[0] as u32, at[1] as u32)
}

fn edits(app: &Application) -> usize {
    app.session.history().depths().0
}

fn stands(app: &Application, name: &str) -> Option<[i64; 2]> {
    let object = app.session.world().object(name)?;
    object.at.map(|at| at.map(i64::from))
}

/// The pointer moves to `to`.
fn motion(app: &mut Application, to: [f32; 2]) {
    let event = Event::MouseMotion {
        timestamp: 0,
        window_id: 0,
        which: 0,
        mousestate: sdl3::mouse::MouseState::from_sdl_state(0),
        x: to[0],
        y: to[1],
        xrel: 0.0,
        yrel: 0.0,
    };
    if let Some(result) = native_input_event(app, &event, WINDOW, WINDOW, false, false) {
        result.unwrap();
    }
}

/// A sub-layer draft, typed in or not, closed by a press on `row`; the rows
/// have moved, and Delete is under the pointer.
fn delete_under(typed: Option<&str>, row: StackMove) -> (tempfile::TempDir, Application, [f32; 2]) {
    let (temporary, mut app) = chosen(&Control::Select);
    let at = widget_point(&mut app, &Control::SubLayer);
    click(&mut app, at, 1, WINDOW);
    if let Some(text) = typed {
        app.tools.select_all().unwrap();
        app.tools.input(text).unwrap();
        app.refresh_ui();
    }
    let at = widget_point(&mut app, &Control::Order(row));
    click(&mut app, at, 1, WINDOW);
    assert_eq!(edits(&app), 1);
    assert_eq!(under(&app, at), Hit::Control(Control::Delete));
    (temporary, app, at)
}

#[test]
fn a_press_that_closes_a_draft_does_not_bring_delete_under_the_next() {
    for (typed, row) in [(Some("3"), StackMove::Up), (None, StackMove::Top)] {
        for clicks in [1, 2] {
            let (_temporary, mut app, at) = delete_under(typed, row);
            if typed.is_some() {
                let object = app.session.world().object("crate_a").unwrap();
                assert_eq!(object.sub_layer, 3, "the press only applied the draft");
            }
            // Part of a notch, and a notch up at the top, scroll nothing.
            for notches in [0, 1] {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                app.wheel(at[0] as u32, at[1] as u32, notches);
            }
            assert_eq!(tap(&mut app, at, clicks, WINDOW), refused());
            assert_eq!(edits(&app), 1);
            assert!(stands(&app, "crate_a").is_some());
        }
    }
}

#[test]
fn a_refused_press_goes_through_after_a_pause_or_a_move_of_the_pointer() {
    let start = || delete_under(None, StackMove::Top);
    // The rest of a quick run stays refused; a press of its own is meant.
    let (_temporary, mut app, at) = start();
    for clicks in 2..=6 {
        assert_eq!(tap(&mut app, at, clicks, WINDOW), refused(), "{clicks}");
    }
    assert_eq!(edits(&app), 1);
    click(&mut app, at, 1, WINDOW);
    assert_eq!((edits(&app), stands(&app, "crate_a")), (2, None));
    // A hand that shakes has not moved away.
    let (_temporary, mut app, at) = start();
    motion(&mut app, [at[0] + 4.0, at[1] - 4.0]);
    assert_eq!(tap(&mut app, [at[0] + 2.0, at[1]], 1, WINDOW), refused());
    // Away and back again it has, before the refusal and after it.
    for tries in [0, 1] {
        for away in [[at[0], at[1] + 5.0], [at[0] - 5.0, at[1]], [-1.0, at[1]]] {
            let (_temporary, mut app, at) = start();
            for _ in 0..tries {
                assert_eq!(tap(&mut app, at, 2, WINDOW), refused());
            }
            motion(&mut app, away);
            motion(&mut app, at);
            click(&mut app, at, 2, WINDOW);
            assert_eq!(
                (edits(&app), stands(&app, "crate_a")),
                (2, None),
                "{away:?}"
            );
        }
    }
}

#[test]
fn a_double_press_on_apply_or_discard_only_closes_the_draft() {
    let mut over_delete = 0;
    for mode in [Control::Select, Control::Move] {
        for (row, text) in [(Control::SubLayer, "1"), (Control::Coordinates, "5, 2")] {
            for (button, typed) in [
                (Control::CancelDraft, false),
                (Control::CancelDraft, true),
                (Control::ApplyDraft, false),
                (Control::ApplyDraft, true),
            ] {
                for notches in 0..12 {
                    let label = format!("{mode:?} {row:?} {button:?} {typed} wheel {notches}");
                    let (_temporary, mut app) = chosen(&mode);
                    app.wheel(WINDOW.0 - 20, 700, -notches);
                    app.refresh_ui();
                    let shown = |app: &Application, control: &Control| {
                        let mut widgets = app.ui.widgets.iter();
                        widgets.any(|widget| widget.control.as_ref() == Some(control))
                    };
                    if !shown(&app, &row) {
                        continue;
                    }
                    let at = widget_point(&mut app, &row);
                    click(&mut app, at, 1, WINDOW);
                    if typed {
                        app.tools.select_all().unwrap();
                        app.tools.input(text).unwrap();
                        app.refresh_ui();
                    }
                    assert!(shown(&app, &button), "{label}");
                    let at = widget_point(&mut app, &button);
                    click(&mut app, at, 1, WINDOW);
                    let saved = usize::from(typed && button == Control::ApplyDraft);
                    assert_eq!(edits(&app), saved, "{label}");
                    assert_eq!(app.tools.draft_text(), None, "{label}");
                    over_delete += usize::from(under(&app, at) == Hit::Control(Control::Delete));
                    let again = tap(&mut app, at, 2, WINDOW);
                    assert!(again.is_ok() || again == refused(), "{label} {again:?}");
                    assert_eq!(edits(&app), saved, "{label}");
                    assert_eq!(app.tools.draft_text(), None, "{label}");
                }
            }
        }
    }
    assert!(over_delete >= 4, "{over_delete}");
}

#[test]
fn a_view_that_changed_between_two_presses_saves_no_order() {
    let mut moved = 0;
    for (start, delta) in ONTO {
        for view in [Keycode::S, Keycode::Minus] {
            let label = format!("{start:?} {delta:?} {view:?}");
            let (_temporary, mut app) = beside(start);
            assert!(app.listed_stack().is_some(), "{label}");
            let at = widget_point(&mut app, &Control::Nudge(delta));
            click(&mut app, at, 1, WINDOW);
            assert_eq!(stands(&app, "crate_a"), Some([5, 3]), "{label}");
            key(&mut app, view).unwrap();
            let order = matches!(under(&app, at), Hit::Control(Control::Order(_)));
            moved += usize::from(order);
            let again = tap(&mut app, at, 1, WINDOW);
            assert_eq!(again == refused(), order, "{label} {again:?}");
            assert_eq!(edits(&app), 1, "{label}");
            assert_eq!(app.tools.draft_text(), None, "{label}");
        }
    }
    assert!(moved >= 6, "{moved}");
}

#[test]
fn an_anchor_list_that_closes_brings_no_order_row_under_the_next_press() {
    for (start, delta) in ONTO {
        let (_temporary, mut app) = beside(start);
        let at = widget_point(&mut app, &Control::PortalAnchors);
        click(&mut app, at, 1, WINDOW);
        let at = widget_point(&mut app, &Control::Nudge(delta));
        click(&mut app, at, 1, WINDOW);
        assert!(matches!(under(&app, at), Hit::Control(Control::Order(_))));
        for clicks in [2, 3] {
            assert_eq!(tap(&mut app, at, clicks, WINDOW), refused(), "{delta:?}");
        }
        assert_eq!((edits(&app), stands(&app, "crate_a")), (1, Some([5, 3])));
    }
}

#[test]
fn a_row_that_the_wheel_brought_is_pressed_at_once() {
    let (_temporary, mut app) = chosen(&Control::Move);
    let at = widget_point(&mut app, &Control::Nudge([-1, 0]));
    click(&mut app, at, 1, WINDOW);
    assert_eq!(stands(&app, "crate_a"), Some([4, 3]));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    app.wheel(at[0] as u32, at[1] as u32, -2);
    app.refresh_ui();
    assert_eq!(under(&app, at), Hit::Control(Control::Nudge([0, -1])));
    for clicks in 2..=3 {
        click(&mut app, at, clicks, WINDOW);
    }
    assert_eq!(stands(&app, "crate_a"), Some([4, 1]));
}

#[test]
fn five_quick_presses_on_move_down_move_five_tiles() {
    let (_temporary, mut app) = beside([5, 0]);
    let at = widget_point(&mut app, &Control::Nudge([0, 1]));
    for clicks in 1..=5 {
        click(&mut app, at, clicks, WINDOW);
    }
    assert_eq!((edits(&app), stands(&app, "crate_a")), (5, Some([5, 5])));
}

#[test]
fn a_draft_keeps_its_own_controls_in_a_quick_run() {
    // The filter's field opens under the pointer and takes the next press.
    let (_temporary, mut app) = delete_application(pile);
    app.control(Control::Place).unwrap();
    app.refresh_ui();
    let at = widget_point(&mut app, &Control::PaletteFilter);
    click(&mut app, at, 1, WINDOW);
    assert_eq!(under(&app, at), Hit::Control(Control::EditDraft));
    click(&mut app, at, 2, WINDOW);
    assert!(app.tools.filter_focused());
    // A quick press on another row is no press at the same place: it closes
    // a draft nobody typed in and goes on, and applies one that was typed in.
    for typed in [false, true] {
        let (_temporary, mut app) = chosen(&Control::Select);
        let at = widget_point(&mut app, &Control::SubLayer);
        click(&mut app, at, 1, WINDOW);
        if typed {
            app.tools.select_all().unwrap();
            app.tools.input("3").unwrap();
            app.refresh_ui();
        }
        let at = widget_point(&mut app, &Control::Order(StackMove::Up));
        click(&mut app, at, 2, WINDOW);
        let object = app.session.world().object("crate_a").unwrap();
        assert_eq!(object.sub_layer, if typed { 3 } else { 0 });
        assert_eq!(edits(&app), 1);
        assert_eq!(app.tools.draft_text(), None);
    }
}

#[test]
fn a_row_that_is_back_under_the_pointer_answers_again() {
    let (_temporary, mut app) = chosen(&Control::Move);
    let at = widget_point(&mut app, &Control::SubLayer);
    for round in 1..=4_u8 {
        assert_eq!(under(&app, at), Hit::Control(Control::SubLayer));
        click(&mut app, at, 1, WINDOW);
        assert_eq!(tap(&mut app, at, 2, WINDOW), refused(), "{round}");
        assert!(app.tools.draft_text().is_some(), "{round}");
        app.tools.select_all().unwrap();
        app.tools.input(&round.to_string()).unwrap();
        app.control(Control::ApplyDraft).unwrap();
        app.refresh_ui();
        assert_eq!(edits(&app), usize::from(round));
    }
}

#[test]
fn a_palette_row_that_the_filter_brought_is_chosen() {
    let (_temporary, mut app) = delete_application(pile);
    app.control(Control::Place).unwrap();
    app.refresh_ui();
    let at = widget_point(&mut app, &Control::PlacePalette("lamp".into()));
    click(&mut app, at, 1, WINDOW);
    app.control(Control::PaletteFilter).unwrap();
    app.tools.input("e").unwrap();
    app.refresh_ui();
    let Hit::Control(Control::PlacePalette(name)) = under(&app, at) else {
        panic!("{:?}", under(&app, at));
    };
    assert_ne!(name, "lamp");
    click(&mut app, at, 1, WINDOW);
    assert_eq!(app.tools.placement_choice(), Some(name.as_str()));
}

#[test]
fn every_row_that_edits_is_refused_under_a_still_pointer() {
    let (_temporary, mut app) = delete_application(pile);
    let at = (1100, 400);
    let mut second = |first: Control, then: &Control| {
        app.pointer_moved(None);
        assert!(!app.refuse_press(at, &Hit::Control(first), 1));
        app.refuse_press(at, &Hit::Control(then.clone()), 1)
    };
    for row in [
        Control::Delete,
        Control::Undo,
        Control::Redo,
        Control::Nudge([1, 0]),
        Control::Order(StackMove::Up),
        Control::SubLayer,
        Control::Coordinates,
        Control::Field("label".into()),
        Control::GradeRoad(tilewright_editor_ui::road::RoadGrade::Flatten),
        Control::ZoneName,
        Control::ZoneParent(None),
        Control::ZoneCreate(None),
        Control::ZoneDelete,
        Control::AnchorCreate,
        Control::AnchorMove,
        Control::AnchorDelete,
        Control::PortalAnchor {
            plane: "main".into(),
            anchor: "arrival".into(),
        },
        Control::PortalLocation,
        Control::PortalClear,
        Control::PortalPick,
        Control::ObjectLook {
            proto: "marker".into(),
            look: None,
        },
    ] {
        // Also after a row that edits nothing.
        assert!(second(Control::ZoneParents, &row), "{row:?}");
        assert!(!second(row.clone(), &row), "{row:?}");
    }
    for row in [
        Control::Select,
        Control::ZoneOverlay,
        Control::PortalAnchors,
    ] {
        assert!(!second(Control::Delete, &row), "{row:?}");
    }
}
