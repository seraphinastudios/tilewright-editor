// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Sculpt mode's Ramp and Cliff tools through real SDL pointer and key
//! events, on the CPU scene path: F reaches them after Smooth and goes back
//! to Raise, a press samples the start height from the committed World, a
//! drag previews with the sculpt marks exactly the cells the engine's plan
//! changes, and the release is one saved `ramp_heights` (its end height
//! sampled there, Keep walkable as `check_walkable`) or `cliff_heights`
//! (its top sampled at the press, its bottom just across the line on the
//! low side chosen with I) that undoes as one step. Keep walkable reads "not for
//! Cliff" while Cliff is chosen and J changes nothing; presses without a
//! height in the range, too steep ramps and steps drawn as cliffs are
//! refused in words. Every world is a temporary copy of the MIT neutral
//! sample with a grant and generated heights.
use super::fixtures::edit_json;
use super::sculpt_mode::{drag, height, heights, marked, release, sculpt_application};
use super::zones::{key, route, sidebar_texts};
use super::{BRUSH_WINDOW, acknowledge_ui, cell_pixel};
use crate::prototype::{Application, WALKABLE_NOT_FOR_CLIFF};
use crate::workspace_ui::Control;
use sdl3::keyboard::Keycode;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use tilewright_editor_ui::Action;
use tilewright_editor_ui::cliff::{Cliff, Side};
use tilewright_editor_ui::ramp::Ramp;
use tilewright_editor_ui::tools::SculptTool;

/// Heights `x - y` in the range -16 to 16.
fn sloped(root: &Path) {
    heights(root, -16, 16, |x, y| x - y);
}

/// Steps of at most `max_step` in the profile.
fn movement(root: &Path, max_step: u32) {
    edit_json(root, "profile/profile.jsonc", |profile| {
        profile["movement"] = json!({"max_step": max_step, "fall_unit": 4});
    });
}

/// Sculpt mode with `tool`, chosen by F from Raise.
fn tool_application(
    tool: SculptTool,
    prepare: impl FnOnce(&Path),
) -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = sculpt_application(prepare);
    while app.tools.sculpt_tool() != tool {
        route(&mut app, &key(Keycode::F)).unwrap();
    }
    acknowledge_ui(&mut app);
    (temporary, app)
}

/// The widget whose text is `text`, anywhere in the sidebar: whether it is
/// enabled and active.
fn row(app: &mut Application, text: &str) -> Option<(bool, bool)> {
    let mut found = None;
    for scroll in (0..64).chain([usize::MAX]) {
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
    app.sidebar_scroll = 0;
    app.refresh_ui();
    found
}

/// Drag on through `through` with the button still down.
fn motion(app: &mut Application, through: &[[i64; 2]]) {
    for &[x, y] in through {
        let at = cell_pixel(app, x, y);
        crate::prototype::native_stroke_motion(app, at, true, BRUSH_WINDOW, BRUSH_WINDOW).unwrap();
    }
}

fn pinned(app: &mut Application) -> String {
    sidebar_texts(app)
        .into_iter()
        .find(|text| text.starts_with("Sculpt: "))
        .unwrap()
}

/// The action of the step the last change saved became.
fn accepted(app: &Application) -> Action {
    assert!(app.session.history().pending().is_none());
    app.session
        .applied_steps()
        .last()
        .and_then(|step| step.origin)
        .map(|origin| origin.action().clone())
        .unwrap()
}

/// The saved `terrain.set` on `height`: each cell's new height.
fn saved(app: &Application) -> BTreeMap<[i64; 2], i32> {
    let sealed: serde_json::Value =
        serde_json::from_str(super::fixtures::saved(&app.session)).unwrap();
    let operation = &sealed["operations"][0];
    assert_eq!(operation["grid"], "height");
    operation["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cell| {
            (
                [
                    cell["at"][0].as_i64().unwrap(),
                    cell["at"][1].as_i64().unwrap(),
                ],
                i32::try_from(cell["value"].as_i64().unwrap()).unwrap(),
            )
        })
        .collect()
}

/// The engine's own answer for the running gesture, from the action its
/// release would record now.
fn engine(app: &Application) -> BTreeMap<[i64; 2], i32> {
    let line = app.tools.line_stroke().unwrap();
    let world = app.session.history().document().world();
    let changes = match line.action(world, app.session.catalog()).unwrap() {
        Action::RampHeights {
            plane,
            layer,
            from,
            to,
            radius,
            from_height,
            to_height,
            check_walkable,
            expected,
        } => app.session.ramp_changes(
            &plane,
            layer,
            &Ramp {
                from,
                to,
                radius,
                from_height,
                to_height,
            },
            check_walkable,
            expected,
        ),
        Action::CliffHeights {
            plane,
            layer,
            from,
            to,
            radius,
            drop,
            top,
            bottom,
            expected,
        } => app.session.cliff_changes(
            &plane,
            layer,
            &Cliff {
                from,
                to,
                radius,
                drop,
                top,
                bottom,
            },
            expected,
        ),
        _ => unreachable!(),
    };
    changes
        .unwrap()
        .into_iter()
        .map(|(at, _, after)| (at, after))
        .collect()
}

#[test]
fn f_cycles_through_all_six_tools_and_each_shows_its_rows() {
    let (_temporary, mut app) = sculpt_application(sloped);
    route(&mut app, &key(Keycode::_8)).unwrap();
    let mut seen = Vec::new();
    for _ in 0..7 {
        seen.push((app.tools.sculpt_tool(), pinned(&mut app)));
        route(&mut app, &key(Keycode::F)).unwrap();
    }
    assert_eq!(
        seen,
        [
            (SculptTool::Raise, "Sculpt: Raise by 8  F".to_owned()),
            (SculptTool::Lower, "Sculpt: Lower by 8  F".to_owned()),
            (SculptTool::Flatten, "Sculpt: Flatten  F".to_owned()),
            (SculptTool::Smooth, "Sculpt: Smooth  F".to_owned()),
            (SculptTool::Ramp, "Sculpt: Ramp  F".to_owned()),
            (SculptTool::Cliff, "Sculpt: Cliff  F".to_owned()),
            (SculptTool::Raise, "Sculpt: Raise by 8  F".to_owned()),
        ]
    );
    // The pinned row moves on too.
    app.control(Control::SculptTool(SculptTool::Smooth.next()))
        .unwrap();
    assert_eq!(app.tools.sculpt_tool(), SculptTool::Ramp);
    assert_eq!(
        row(&mut app, "Ramp: drag from start to end"),
        Some((true, true))
    );
    assert_eq!(
        row(&mut app, "Cliff: drag along the top edge"),
        Some((true, false))
    );
    assert_eq!(
        app.status_label(),
        "Ready. Drag from where the ramp starts to where it ends."
    );
    // A ramp samples both heights: the steps are dimmed and do nothing,
    // and there is no side.
    assert_eq!(row(&mut app, "Step 8  8"), Some((false, true)));
    route(&mut app, &key(Keycode::_1)).unwrap();
    assert_eq!(app.tools.sculpt_step(), 8);
    assert_eq!(row(&mut app, "Low side: left of the drag  I"), None);
    route(&mut app, &key(Keycode::I)).unwrap();
    assert_eq!(app.tools.cliff_drop(), Side::Left);
    // A cliff samples both its heights too: the steps are dimmed, and I
    // chooses its low side.
    route(&mut app, &key(Keycode::F)).unwrap();
    assert_eq!(app.tools.sculpt_tool(), SculptTool::Cliff);
    assert_eq!(
        app.status_label(),
        "Ready. Drag along the cliff's top edge; it drops to the ground just across it on the left of the drag (I switches)."
    );
    assert_eq!(row(&mut app, "Step 8  8"), Some((false, true)));
    assert_eq!(
        row(&mut app, "Low side: left of the drag  I"),
        Some((true, true))
    );
    route(&mut app, &key(Keycode::I)).unwrap();
    assert_eq!(app.tools.cliff_drop(), Side::Right);
    assert_eq!(
        row(&mut app, "Low side: right of the drag  I"),
        Some((true, true))
    );
    route(&mut app, &key(Keycode::_1)).unwrap();
    assert_eq!(app.tools.sculpt_step(), 8);
    assert_eq!(pinned(&mut app), "Sculpt: Cliff  F");
    assert_eq!(
        app.status_label(),
        "Ready. Drag along the cliff's top edge; it drops to the ground just across it on the right of the drag (I switches)."
    );
    // The side is kept across tools and modes; I is Cliff's alone.
    route(&mut app, &key(Keycode::F)).unwrap();
    route(&mut app, &key(Keycode::I)).unwrap();
    assert_eq!(app.tools.cliff_drop(), Side::Right);
    assert!(app.notice.is_none());
}

#[test]
fn a_ramp_drag_previews_exactly_the_one_ramp_its_release_saves() {
    let (temporary, mut app) = tool_application(SculptTool::Ramp, sloped);
    let chunk = temporary
        .path()
        .join("world")
        .join(super::sculpt_mode::MAIN);
    let original = fs::read(&chunk).unwrap();
    let before = super::fixtures::revision(&app.session);
    // Pressed alone: nothing to change yet.
    drag(&mut app, [1, 1], &[]);
    assert_eq!(
        app.status_label(),
        "Ramp from (1, 1) at 0: drag to where it ends, then release."
    );
    assert!(marked(&mut app).is_empty());
    // Through (3, 4), to (6, 1): only the last sample counts. Along row 1
    // the ramp from 0 to 5 is the ground already; rows 0 and 2 change.
    motion(&mut app, &[[3, 4], [6, 1]]);
    let expected: BTreeMap<[i64; 2], i32> = (1..=6)
        .flat_map(|x| {
            let along = i32::try_from(x).unwrap() - 1;
            [([x, 0], along), ([x, 2], along)]
        })
        .collect();
    assert_eq!(engine(&app), expected);
    assert_eq!(
        marked(&mut app),
        expected.keys().copied().collect::<BTreeSet<_>>()
    );
    assert_eq!(
        app.status_label(),
        "Ramp from (1, 1) at 0 to (6, 1) at 5, radius 1, 12 to change; release to apply."
    );
    assert_eq!(
        Application::sculpt_frame(&app).unwrap(),
        json!({"tool": "ramp", "from": [1, 1], "to": [6, 1], "radius": 1,
            "from_height": 0, "to_height": 5, "changes": 12,
            "first": [[1, 0], [1, 2], [2, 0], [2, 2], [3, 0], [3, 2], [4, 0], [4, 2]]})
    );
    release(&mut app, [6, 1]).unwrap();
    assert!(marked(&mut app).is_empty());
    assert!(!app.tools.stroking());
    assert_eq!(
        accepted(&app),
        Action::RampHeights {
            plane: "main".into(),
            layer: 0,
            from: [1, 1],
            to: [6, 1],
            radius: 1,
            from_height: 0,
            to_height: 5,
            // The sample has no movement limits.
            check_walkable: false,
            expected: before,
        }
    );
    // Preview and saved change are the same cells.
    assert_eq!(saved(&app), expected);
    for (&[x, y], &after) in &expected {
        assert_eq!(height(&app, x, y), after);
    }
    assert_eq!(app.session.history().depths(), (1, 0));
    // One undo step takes the whole ramp.
    route(&mut app, &key(Keycode::Z)).unwrap();
    assert_eq!(app.session.history().depths(), (0, 1));
    assert_eq!(fs::read(&chunk).unwrap(), original);
    assert_eq!(height(&app, 3, 0), 3);
}

#[test]
fn keep_walkable_checks_a_ramp_and_refuses_one_too_steep_in_the_engines_words() {
    // Steps of at most 1; heights 3x along row 1 and 0 elsewhere.
    let (_temporary, mut app) = tool_application(SculptTool::Ramp, |root| {
        heights(
            root,
            -16,
            16,
            |x, y| if y == 1 { (3 * x).min(16) } else { 0 },
        );
        movement(root, 1);
    });
    assert_eq!(row(&mut app, "Keep walkable: on  J"), Some((true, true)));
    drag(&mut app, [0, 1], &[[5, 1]]);
    let reason = "ramp too steep to walk: the side edge from (0, 0) at height 0 to (1, 0) at height 3 rises 3, more than the profile's movement.max_step 1; the ramp rises 15 between ends 5 tiles apart along x or y; with its ends at least 15 tiles apart along x or y it would pass";
    assert_eq!(
        app.status_label(),
        format!(
            "Ramp from (0, 1) at 0 to (5, 1) at 15, radius 1 (checked walkable) refused: {reason}"
        )
    );
    assert!(marked(&mut app).is_empty());
    assert_eq!(
        Application::sculpt_frame(&app).unwrap(),
        json!({"tool": "ramp", "from": [0, 1], "to": [5, 1], "radius": 1,
            "from_height": 0, "to_height": 15, "check_walkable": true, "refused": reason})
    );
    let error = release(&mut app, [5, 1]).unwrap_err();
    assert!(error.contains(reason), "{error}");
    assert_eq!(app.session.history().depths(), (0, 0));
    // A gentle one passes the check and records it.
    acknowledge_ui(&mut app);
    drag(&mut app, [0, 2], &[[3, 2]]);
    release(&mut app, [3, 2]).unwrap();
    assert!(matches!(
        accepted(&app),
        Action::RampHeights {
            check_walkable: true,
            ..
        }
    ));
    // J off: the steep one is the rule alone.
    route(&mut app, &key(Keycode::J)).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [0, 1], &[[5, 1]]);
    assert!(app.status_label().ends_with("; release to apply."));
    release(&mut app, [5, 1]).unwrap();
    assert!(matches!(
        accepted(&app),
        Action::RampHeights {
            check_walkable: false,
            from_height: 0,
            to_height: 15,
            ..
        }
    ));
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_cliff_drops_to_the_ground_sampled_across_the_line_and_keep_walkable_is_not_for_it() {
    // Rows 0 to 2 at 0, row 3 at -1 and the rows below at -8, under steps
    // of at most 2.
    let ground = |y: i64| match y {
        ..=2 => 0,
        3 => -1,
        _ => -8,
    };
    let (temporary, mut app) = tool_application(SculptTool::Cliff, |root| {
        heights(root, -16, 16, |_, y| ground(y));
        movement(root, 2);
    });
    let chunk = temporary
        .path()
        .join("world")
        .join(super::sculpt_mode::MAIN);
    let original = fs::read(&chunk).unwrap();
    // The toggle is shown as not applying, and J leaves it as it is.
    assert!(app.tools.keep_walkable());
    assert_eq!(
        row(&mut app, "Keep walkable: not for Cliff"),
        Some((false, false))
    );
    assert_eq!(row(&mut app, "Keep walkable: on  J"), None);
    assert_eq!(
        route(&mut app, &key(Keycode::J)).unwrap_err(),
        WALKABLE_NOT_FOR_CLIFF
    );
    assert_eq!(
        app.control(Control::KeepWalkable).unwrap_err(),
        WALKABLE_NOT_FOR_CLIFF
    );
    assert!(app.tools.keep_walkable());
    // Drawn toward growing x from (1, 2), its left is (1, 1), level with
    // the top: not lower, refused in the tool's words before the release.
    acknowledge_ui(&mut app);
    drag(&mut app, [1, 2], &[[6, 2]]);
    let words = "The low side is not lower than the top edge: tile (1, 1), just across the line, stands at 0 and the top at 0. Lower it first, or use Flatten.";
    assert_eq!(
        app.status_label(),
        format!("Cliff from (1, 2) to (6, 2), top 0, low side left of the drag refused: {words}")
    );
    assert!(marked(&mut app).is_empty());
    assert_eq!(release(&mut app, [6, 2]).unwrap_err(), words);
    // Its right is (1, 3), at -1: a drop of 1 is a step under max_step 2,
    // refused in the engine's words.
    route(&mut app, &key(Keycode::I)).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [1, 2], &[[6, 2]]);
    let reason = "a cliff drop of 1 (top 0, bottom -1) is at most the profile's movement.max_step 2, so it can be walked: that is a step; use Flatten";
    assert_eq!(
        app.status_label(),
        format!(
            "Cliff from (1, 2) to (6, 2), top 0, bottom -1, low side right of the drag, radius 1 refused: {reason}"
        )
    );
    let error = release(&mut app, [6, 2]).unwrap_err();
    assert!(error.contains(reason), "{error}");
    assert_eq!(app.session.history().depths(), (0, 0));
    // From (1, 3), at -1, its right is (1, 4), at -8: a cliff of 7.
    acknowledge_ui(&mut app);
    let before = super::fixtures::revision(&app.session);
    drag(&mut app, [1, 3], &[]);
    assert_eq!(
        app.status_label(),
        "Cliff from (1, 3), top -1, low side right of the drag: drag along its edge, then release."
    );
    // Keys while dragging change nothing: the side is fixed at the press.
    route(&mut app, &key(Keycode::I)).unwrap();
    assert_eq!(app.tools.cliff_drop(), Side::Right);
    motion(&mut app, &[[6, 3]]);
    let expected: BTreeMap<[i64; 2], i32> = (1..=6)
        .flat_map(|x| [([x, 2], -1), ([x, 3], -1), ([x, 4], -8)])
        .filter(|&([_, y], after)| ground(y) != after)
        .map(|(at, after)| (at, i32::try_from(after).unwrap()))
        .collect();
    assert_eq!(expected.len(), 6);
    assert_eq!(engine(&app), expected);
    assert_eq!(
        marked(&mut app),
        expected.keys().copied().collect::<BTreeSet<_>>()
    );
    assert_eq!(
        app.status_label(),
        "Cliff from (1, 3) to (6, 3), top -1, bottom -8, low side right of the drag, radius 1, 6 to change; release to apply."
    );
    let frame = Application::sculpt_frame(&app).unwrap();
    assert_eq!(
        (&frame["top"], &frame["bottom"], &frame["drop"]),
        (&json!(-1), &json!(-8), &json!("right"))
    );
    release(&mut app, [6, 3]).unwrap();
    assert_eq!(
        accepted(&app),
        Action::CliffHeights {
            plane: "main".into(),
            layer: 0,
            from: [1, 3],
            to: [6, 3],
            radius: 1,
            drop: Side::Right,
            top: -1,
            bottom: -8,
            expected: before,
        }
    );
    assert_eq!(saved(&app), expected);
    assert_eq!([height(&app, 3, 2), height(&app, 3, 4)], [-1, -8]);
    assert_eq!(app.session.history().depths(), (1, 0));
    route(&mut app, &key(Keycode::Z)).unwrap();
    assert_eq!(fs::read(&chunk).unwrap(), original);
    // The left side, drawn back toward smaller x from (6, 3): its left is
    // (6, 4), down the screen, at -8.
    route(&mut app, &key(Keycode::I)).unwrap();
    assert_eq!(app.tools.cliff_drop(), Side::Left);
    acknowledge_ui(&mut app);
    drag(&mut app, [6, 3], &[[1, 3]]);
    release(&mut app, [1, 3]).unwrap();
    assert!(matches!(
        accepted(&app),
        Action::CliffHeights {
            drop: Side::Left,
            top: -1,
            bottom: -8,
            ..
        }
    ));
    assert_eq!([height(&app, 3, 2), height(&app, 3, 4)], [-1, -8]);
    // Back on another tool, the toggle is J's again, as it was.
    route(&mut app, &key(Keycode::F)).unwrap();
    assert_eq!(row(&mut app, "Keep walkable: on  J"), Some((true, true)));
}

#[test]
fn a_cliffs_low_side_without_a_height_in_the_range_is_refused_before_release() {
    // A view over chunk 0_0 and the chunk 1_0 that does not exist; (30, 2)
    // stands at 30, outside the range -8 to 8.
    let (_temporary, mut app) = tool_application(SculptTool::Cliff, |root| {
        heights(root, -8, 8, |x, y| if [x, y] == [30, 2] { 30 } else { 0 });
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["view"]["bounds"] = json!([28, 0, 8, 6]);
        });
    });
    // Drawn down from (31, 1), its left is (32, 1), without a chunk.
    drag(&mut app, [31, 1], &[[31, 4]]);
    let words =
        "Cliff needs ground just across the line on its low side: tile (32, 1) has no map chunk.";
    assert_eq!(
        app.status_label(),
        format!("Cliff from (31, 1) to (31, 4), top 0, low side left of the drag refused: {words}")
    );
    assert!(marked(&mut app).is_empty());
    assert_eq!(release(&mut app, [31, 4]).unwrap_err(), words);
    // Drawn down from (31, 2), its right is (30, 2), at 30.
    route(&mut app, &key(Keycode::I)).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [31, 2], &[[31, 5]]);
    let words = "Cliff refused: tile (30, 2), just across the line on its low side, has height 30, outside the granted range -8 to 8; draw the cliff where the low side is inside it.";
    assert!(
        app.status_label().ends_with(words),
        "{}",
        app.status_label()
    );
    assert_eq!(release(&mut app, [31, 5]).unwrap_err(), words);
    assert_eq!(app.session.history().depths(), (0, 0));
}

#[test]
fn presses_and_ramp_ends_without_a_height_in_the_range_are_refused_in_words() {
    // A view over chunk 0_0 and the chunk 1_0 that does not exist; (30, 2)
    // stands at 30, outside the range -8 to 8.
    for (tool, name) in [(SculptTool::Ramp, "Ramp"), (SculptTool::Cliff, "Cliff")] {
        let (_temporary, mut app) = tool_application(tool, |root| {
            heights(root, -8, 8, |x, y| if [x, y] == [30, 2] { 30 } else { 0 });
            edit_json(root, "preview.jsonc", |catalog| {
                catalog["view"]["bounds"] = json!([28, 0, 8, 6]);
            });
        });
        let press = |app: &mut Application, [x, y]: [i64; 2]| {
            let pixel = cell_pixel(app, x, y);
            crate::prototype::native_pointer(app, pixel, BRUSH_WINDOW, BRUSH_WINDOW)
        };
        assert_eq!(
            press(&mut app, [30, 2]).unwrap_err(),
            format!(
                "{name} refused: tile (30, 2) has height 30, outside the granted range -8 to 8; start on a tile inside it."
            )
        );
        assert!(!app.tools.stroking());
        acknowledge_ui(&mut app);
        assert_eq!(
            press(&mut app, [33, 1]).unwrap_err(),
            format!(
                "{name} needs a starting tile with ground: tile ({}, 1) has no map chunk.",
                33
            )
        );
        assert!(!app.tools.stroking());
        assert_eq!(app.session.history().depths(), (0, 0));
        if tool != SculptTool::Ramp {
            continue;
        }
        // A ramp's end is sampled where the drag is, and at the release.
        acknowledge_ui(&mut app);
        drag(&mut app, [29, 1], &[[33, 1]]);
        let words = "Ramp needs an end tile with ground: tile (33, 1) has no map chunk.";
        assert_eq!(
            app.status_label(),
            format!("Ramp from (29, 1) at 0 to (33, 1) refused: {words}")
        );
        assert!(marked(&mut app).is_empty());
        assert_eq!(release(&mut app, [33, 1]).unwrap_err(), words);
        assert!(!app.tools.stroking());
        assert_eq!(app.session.history().depths(), (0, 0));
    }
}

#[test]
fn escape_abandons_a_ramp_or_cliff_and_nothing_is_saved() {
    for tool in [SculptTool::Ramp, SculptTool::Cliff] {
        let (_temporary, mut app) = tool_application(tool, sloped);
        // A cliff from (1, 1) to (6, 1) dropping right samples (1, 2), at
        // -1 under the top 0.
        route(&mut app, &key(Keycode::I)).unwrap();
        acknowledge_ui(&mut app);
        drag(&mut app, [1, 1], &[[6, 1]]);
        assert!(app.tools.stroking());
        assert!(!marked(&mut app).is_empty());
        // A running gesture owns the keyboard: F does not change the tool.
        route(&mut app, &key(Keycode::F)).unwrap();
        assert_eq!(app.tools.sculpt_tool(), tool);
        route(&mut app, &key(Keycode::Escape)).unwrap();
        assert!(!app.tools.stroking());
        assert!(marked(&mut app).is_empty());
        assert!(Application::sculpt_frame(&app).is_none());
        assert_eq!(app.session.history().depths(), (0, 0));
    }
}

#[test]
fn a_click_or_a_second_press_saves_nothing() {
    for (tool, words) in [
        (
            SculptTool::Ramp,
            "A ramp needs two tiles: press where it starts and release where it ends; nothing was prepared.",
        ),
        (
            SculptTool::Cliff,
            "A cliff needs two tiles: press on one end of its top edge and release on the other; nothing was prepared.",
        ),
    ] {
        let (_temporary, mut app) = tool_application(tool, sloped);
        route(&mut app, &key(Keycode::_8)).unwrap();
        acknowledge_ui(&mut app);
        // A click: the release on the pressed tile is refused in words.
        drag(&mut app, [2, 2], &[]);
        assert_eq!(
            Application::sculpt_frame(&app).unwrap()["refused"],
            json!(words)
        );
        assert_eq!(release(&mut app, [2, 2]).unwrap_err(), words);
        assert!(!app.tools.stroking());
        // A press while a gesture runs means its release was missed: it
        // ends that gesture, and nothing is saved.
        acknowledge_ui(&mut app);
        drag(&mut app, [1, 1], &[[6, 4]]);
        let pixel = cell_pixel(&mut app, 3, 3);
        assert!(
            crate::prototype::native_pointer(&mut app, pixel, BRUSH_WINDOW, BRUSH_WINDOW).is_err()
        );
        assert!(!app.tools.stroking());
        assert_eq!(app.session.history().depths(), (0, 0));
    }
}

#[test]
fn the_side_and_keep_walkable_outlive_cliff_across_modes() {
    let (_temporary, mut app) = tool_application(SculptTool::Cliff, |root| {
        sloped(root);
        movement(root, 2);
    });
    route(&mut app, &key(Keycode::I)).unwrap();
    assert_eq!(app.tools.cliff_drop(), Side::Right);
    // In Terrain mode, Cliff still the remembered sculpt tool, J is Grade
    // road's toggle again.
    route(&mut app, &key(Keycode::T)).unwrap();
    route(&mut app, &key(Keycode::J)).unwrap();
    assert!(!app.tools.keep_walkable());
    route(&mut app, &key(Keycode::J)).unwrap();
    assert!(app.tools.keep_walkable());
    // Back in Sculpt mode: still Cliff, still the right side.
    route(&mut app, &key(Keycode::U)).unwrap();
    assert_eq!(app.tools.sculpt_tool(), SculptTool::Cliff);
    assert_eq!(app.tools.cliff_drop(), Side::Right);
    assert_eq!(
        row(&mut app, "Low side: right of the drag  I"),
        Some((true, true))
    );
    assert_eq!(
        row(&mut app, "Keep walkable: not for Cliff"),
        Some((false, false))
    );
}

#[test]
fn a_ramps_changes_this_view_does_not_draw_are_counted_like_brush_strokes() {
    // Top-down, range -8 to 8: (3, 0) at i32::MAX and (4, 0) at 100000 are
    // so far off that their tiles are not drawn; (1, 0) at 5 is.
    let (_temporary, mut app) = tool_application(SculptTool::Ramp, |root| {
        heights(root, -8, 8, |x, y| match [x, y] {
            [1, 0] => 5,
            [3, 0] => i64::from(i32::MAX),
            [4, 0] => 100_000,
            _ => 0,
        });
    });
    // A level ramp at 0 along row 1 levels row 0 too.
    drag(&mut app, [0, 1], &[[6, 1]]);
    assert_eq!(
        engine(&app).keys().copied().collect::<BTreeSet<_>>(),
        BTreeSet::from([[1, 0], [3, 0], [4, 0]])
    );
    assert_eq!(marked(&mut app), BTreeSet::from([[1, 0]]));
    assert_eq!(
        app.status_label(),
        "Ramp from (0, 1) at 0 to (6, 1) at 0, radius 1, 3 to change, 2 not drawn at this view; release to apply."
    );
    assert_eq!(
        Application::sculpt_frame(&app).unwrap()["undrawn"],
        json!({"count": 2, "first": [[3, 0], [4, 0]]})
    );
}
