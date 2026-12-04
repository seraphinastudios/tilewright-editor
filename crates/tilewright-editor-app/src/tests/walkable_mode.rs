// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Keep walkable through real SDL pointer and key events, on the CPU scene
//! path: the toggle in Sculpt mode and in the Grade road rows (and J), on
//! by default when the profile has movement limits and unavailable,
//! saying why, without them; a stroke records `walkable`, its preview
//! marks and counts the clamped plan, and Review says the edit was kept
//! walkable. Every world is a temporary copy of the MIT neutral sample with
//! a grant, generated heights and, where named, a profile `movement`; the
//! committed sample has none of them.
use super::acknowledge_ui;
use super::fixtures::edit_json;
use super::road::{click, press, road_application};
use super::sculpt_mode::{drag, engine, heights, marked, release, sculpt_application};
use super::zones::{key, route};
use crate::prototype::{Application, WALKABLE_UNAVAILABLE, WALKABLE_UNAVAILABLE_ROW};
use crate::workspace_ui::Control;
use sdl3::keyboard::Keycode;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use tilewright_editor_ui::Action;
use tilewright_editor_ui::brush::Brush;

/// Steps of at most `max_step` in the profile.
fn movement(root: &Path, max_step: u32) {
    edit_json(root, "profile/profile.jsonc", |profile| {
        profile["movement"] = json!({"max_step": max_step, "fall_unit": 4});
    });
}

/// Flat ground at 0, the range -16 to 16, and steps of at most 2.
fn walkable_ground(root: &Path) {
    heights(root, -16, 16, |_, _| 0);
    movement(root, 2);
}

/// The widget whose text is `text`, anywhere in the sidebar: whether it is
/// enabled and active.
fn row(app: &mut Application, text: &str) -> Option<(bool, bool)> {
    let mut found = None;
    for scroll in [usize::MAX, 0] {
        app.sidebar_scroll = scroll;
        app.refresh_ui();
        found = found.or_else(|| {
            app.ui
                .widgets
                .iter()
                .find(|widget| widget.text == text)
                .map(|widget| (widget.enabled, widget.active))
        });
    }
    found
}

/// The pending `terrain.set` on `height`: each cell's new height.
fn pending(app: &Application) -> BTreeMap<[i64; 2], i64> {
    let sealed: serde_json::Value =
        serde_json::from_str(app.session.history().pending().unwrap().sealed()).unwrap();
    sealed["operations"][0]["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cell| {
            (
                [
                    cell["at"][0].as_i64().unwrap(),
                    cell["at"][1].as_i64().unwrap(),
                ],
                cell["value"].as_i64().unwrap(),
            )
        })
        .collect()
}

/// Accept the pending change; the action of the step it became.
fn accepted(app: &mut Application) -> Action {
    press(app, Keycode::Return).unwrap();
    assert!(app.session.history().pending().is_none());
    app.session
        .applied_steps()
        .last()
        .and_then(|step| step.origin)
        .map(|origin| origin.action().clone())
        .unwrap()
}

/// The 3 x 3 block around (3, 3).
fn block() -> BTreeSet<[i64; 2]> {
    (2..5).flat_map(|x| (2..5).map(move |y| [x, y])).collect()
}

#[test]
fn a_stroke_keeps_walkable_by_default_and_j_turns_it_off() {
    let (_temporary, mut app) = sculpt_application(walkable_ground);
    route(&mut app, &key(Keycode::_8)).unwrap();
    acknowledge_ui(&mut app);
    assert_eq!(row(&mut app, "Keep walkable: on  J"), Some((true, true)));
    // Raise the block by 8: the preview marks the clamped plan (every
    // cell, eased), the status line says it is kept walkable.
    drag(&mut app, [3, 3], &[]);
    assert_eq!(marked(&mut app), block());
    assert_eq!(engine(&app), block());
    assert_eq!(
        app.status_label(),
        "Raising 9 cells by 8 (kept walkable), 9 to change; release to review."
    );
    let frame = Application::sculpt_frame(&app).unwrap();
    assert_eq!(frame["walkable"], json!(true));
    assert_eq!(frame["held"], json!(0));
    release(&mut app, [3, 3]).unwrap();
    // A ramp: the ring one step from the ground, the centre two.
    let mut ramp: BTreeMap<[i64; 2], i64> = block().into_iter().map(|at| (at, 2)).collect();
    ramp.insert([3, 3], 4);
    assert_eq!(pending(&app), ramp);
    // Review says so.
    assert!(
        app.session
            .pending_warnings()
            .contains(&"Kept walkable (steps of at most 2): 9 cells eased.".to_owned()),
        "{:?}",
        app.session.pending_warnings()
    );
    assert!(matches!(
        accepted(&mut app),
        Action::AdjustHeights {
            walkable: true,
            amount: 8,
            ..
        }
    ));
    // J turns it off: the rule alone.
    route(&mut app, &key(Keycode::J)).unwrap();
    assert!(!app.tools.keep_walkable());
    assert_eq!(row(&mut app, "Keep walkable: off  J"), Some((true, false)));
    acknowledge_ui(&mut app);
    drag(&mut app, [3, 3], &[]);
    assert_eq!(
        app.status_label(),
        "Raising 9 cells by 8, 9 to change; release to review."
    );
    assert!(
        Application::sculpt_frame(&app)
            .unwrap()
            .get("walkable")
            .is_none()
    );
    release(&mut app, [3, 3]).unwrap();
    assert!(pending(&app).values().all(|height| *height >= 10));
    assert!(
        app.session
            .pending_warnings()
            .iter()
            .all(|note| !note.contains("walkable"))
    );
    assert!(matches!(
        accepted(&mut app),
        Action::AdjustHeights {
            walkable: false,
            ..
        }
    ));
    // The row turns it on again.
    app.control(Control::KeepWalkable).unwrap();
    assert!(app.tools.keep_walkable());
}

#[test]
fn held_cells_are_counted_in_the_preview() {
    // A cliff of 3 east of x = 4, under steps of at most 1.
    let (_temporary, mut app) = sculpt_application(|root| {
        heights(root, -16, 16, |x, _| if x >= 5 { 3 } else { 0 });
        movement(root, 1);
    });
    app.tools.set_brush(Brush::default());
    acknowledge_ui(&mut app);
    // Raising (2, 3) to (4, 3) by 1: (4, 3) would have to be within 1 of
    // (5, 3) at 3 and of (4, 2) at 0, so it is held; the others rise.
    drag(&mut app, [2, 3], &[[4, 3]]);
    assert_eq!(
        app.status_label(),
        "Raising 3 cells by 1 (kept walkable), 2 to change, 1 held to keep it walkable; release to review."
    );
    assert_eq!(marked(&mut app), BTreeSet::from([[2, 3], [3, 3]]));
    let frame = Application::sculpt_frame(&app).unwrap();
    assert_eq!(
        frame,
        json!({"amount": 1, "cells": 3, "changes": 2, "at_end": 0, "missing": 0,
            "walkable": true, "held": 1, "first": [[2, 3], [3, 3]]})
    );
    release(&mut app, [4, 3]).unwrap();
    assert_eq!(
        app.session.pending_warnings()[0],
        "Kept walkable (steps of at most 1): 1 cell held at its height."
    );
    press(&mut app, Keycode::Escape).unwrap();
    acknowledge_ui(&mut app);
    // Held entirely: the engine's words.
    drag(&mut app, [4, 3], &[]);
    let status = app.status_label();
    assert!(
        status.starts_with(
            "Raising 1 cell by 1 (kept walkable) refused: keeping it walkable leaves no cell to change"
        ),
        "{status}"
    );
    app.interrupt_stroke();
}

#[test]
fn without_movement_limits_the_toggle_is_unavailable_and_says_why() {
    let (_temporary, mut app) = sculpt_application(|root| heights(root, -16, 16, |_, _| 0));
    assert_eq!(
        row(&mut app, WALKABLE_UNAVAILABLE_ROW),
        Some((false, false))
    );
    assert!(row(&mut app, "Keep walkable: on  J").is_none());
    assert_eq!(
        route(&mut app, &key(Keycode::J)).unwrap_err(),
        WALKABLE_UNAVAILABLE
    );
    assert_eq!(
        app.control(Control::KeepWalkable).unwrap_err(),
        WALKABLE_UNAVAILABLE
    );
    // The toggle stays on, and strokes record the rule alone.
    assert!(app.tools.keep_walkable());
    route(&mut app, &key(Keycode::_8)).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [3, 3], &[]);
    assert_eq!(
        app.status_label(),
        "Raising 9 cells by 8, 9 to change; release to review."
    );
    release(&mut app, [3, 3]).unwrap();
    assert!(matches!(
        accepted(&mut app),
        Action::AdjustHeights {
            walkable: false,
            ..
        }
    ));
}

#[test]
fn grading_a_road_keeps_it_walkable_with_the_toggle() {
    // Bumpy ground (-2 to 2) under steps of at most 1.
    let (_temporary, mut app) = road_application(7, |root| {
        heights(root, -8, 8, |x, y| (x * 7 + y * 3).rem_euclid(5) - 2);
        movement(root, 1);
    });
    app.tools.set_brush(Brush::default());
    acknowledge_ui(&mut app);
    assert_eq!(row(&mut app, "Keep walkable: on  J"), Some((true, true)));
    for at in [[1, 3], [6, 3]] {
        click(&mut app, at).unwrap();
    }
    press(&mut app, Keycode::Return).unwrap();
    accepted(&mut app);
    // E smooths the road, kept walkable.
    press(&mut app, Keycode::E).unwrap();
    assert!(
        app.session
            .pending_warnings()
            .iter()
            .any(|note| note.starts_with("Kept walkable (steps of at most 1)")),
        "{:?}",
        app.session.pending_warnings()
    );
    assert!(matches!(
        accepted(&mut app),
        Action::SmoothHeights { walkable: true, .. }
    ));
    // J turns it off; L flattens the road with the rule alone.
    route(&mut app, &key(Keycode::J)).unwrap();
    assert_eq!(row(&mut app, "Keep walkable: off  J"), Some((true, false)));
    press(&mut app, Keycode::L).unwrap();
    assert!(matches!(
        accepted(&mut app),
        Action::FlattenHeights {
            walkable: false,
            ..
        }
    ));
}
