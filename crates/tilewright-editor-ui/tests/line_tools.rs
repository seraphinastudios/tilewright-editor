// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Sculpt mode's Ramp and Cliff tools in the headless tool state
//! (`tilewright_editor_ui::line_stroke`): a press samples the start height
//! from the committed World, a drag moves only the far end, and the release
//! records one `ramp_heights` (its end height sampled there, Keep walkable
//! as `check_walkable`) or one `cliff_heights` (top sampled at the press,
//! bottom the step below, the chosen side), the preview the engine gives
//! for it is the dispatch, and it publishes and undoes as one step. Samples
//! on a tile without a chunk or outside the range are refused in words.
//! The fixture is a temporary copy of the neutral sample with a grant and
//! generated heights.
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::{fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewLimits, SelectionKey, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::brush::{Brush, BrushShape};
use tilewright_editor_ui::cliff::Side;
use tilewright_editor_ui::line_stroke::{self, LineShape, Sample};
use tilewright_editor_ui::tools::{SculptTool, ToolMode, ToolState};
use tilewright_editor_ui::{Action, Actor, Session, SessionError, inspector};

const CHUNK: &str = "planes/main/layers/0/0_0.jsonc";
const MIN: i32 = -16;
const MAX: i32 = 16;

fn copy_tree(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}
fn edit_json(root: &Path, path: &str, change: impl FnOnce(&mut Value)) {
    let path = root.join(path);
    let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut value);
    fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
}
/// The generated height of plane cell `[x, y]` of chunk `0_0`: `x` along
/// the first row, so ramps between two tiles of it climb, and `x - y`
/// elsewhere.
fn generated([x, y]: [i64; 2]) -> i32 {
    i32::try_from(x - y).unwrap()
}
fn set_heights(root: &Path, height: impl Fn([i64; 2]) -> i32) {
    let rows: Vec<Vec<i32>> = (0..32)
        .map(|y| (0..32).map(|x| height([x, y])).collect())
        .collect();
    edit_json(root, CHUNK, |chunk| {
        chunk["terrain"]["height"] = json!({ "rows": rows });
    });
}
fn open(root: &Path) -> Session {
    let document = WorldDocument::open(root).unwrap();
    let (catalog, resources) = loader::load(
        document.source(),
        document.world(),
        PreviewLimits::default(),
    )
    .unwrap();
    Session::new(
        History::new(document),
        catalog,
        resources,
        Actor::new("agent:heights").unwrap(),
    )
}
/// The sample with the range -16 to 16 and heights `x - y`, then
/// `configure`.
fn fixture_with(configure: impl FnOnce(&Path)) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        catalog["editing"]["heights"] = json!({"min": MIN, "max": MAX});
    });
    set_heights(dir.path(), generated);
    configure(dir.path());
    let session = open(dir.path());
    (dir, session)
}
fn movement(root: &Path, max_step: u32) {
    edit_json(root, "profile/profile.jsonc", |profile| {
        profile["movement"] = json!({"max_step": max_step, "fall_unit": 4});
    });
}
#[derive(Default)]
struct Records(Vec<String>);
impl RecoveryStore for Records {
    fn retain(&mut self, inverse: &str) -> Result<(), String> {
        self.0.push(inverse.into());
        Ok(())
    }
}
fn revision(session: &Session) -> [u8; 32] {
    session.history().document().revision()
}
fn floor_cell([x, y]: [i64; 2]) -> SelectionKey {
    SelectionKey::Cell {
        plane: "main".into(),
        layer: 0,
        grid: "floor".into(),
        x,
        y,
    }
}
fn line_tools(tool: SculptTool, step: u16, radius: u16) -> ToolState {
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Sculpt);
    tools.set_sculpt_tool(tool);
    tools.set_sculpt_step(step).unwrap();
    tools.set_brush(Brush {
        shape: BrushShape::Square,
        radius,
    });
    tools
}
/// Select `start`, sample its height as the desktop's press does, and
/// begin the gesture there.
fn press(session: &mut Session, tools: &mut ToolState, start: [i64; 2]) -> Result<(), String> {
    session
        .dispatch(
            Action::Select {
                generation: session.generation(),
                key: floor_cell(start),
            },
            &mut Records::default(),
        )
        .unwrap();
    let what = if tools.sculpt_tool() == SculptTool::Ramp {
        Sample::RampStart
    } else {
        Sample::CliffTop
    };
    let height = line_stroke::sample(
        session.history().document().world(),
        session.catalog(),
        "main",
        0,
        start,
        what,
    )?;
    let key = session.selection().unwrap().clone();
    let inspected = inspector::inspect(
        session.world(),
        session.catalog(),
        session.selection(),
        session.generation(),
        revision(session),
    );
    tools
        .begin_line_stroke(&inspected, &key, !session.can_prepare(), height)
        .map_err(|error| error.to_string())
}
/// Press at `from`, drag through `through`, release: the recorded action.
fn gesture(
    session: &mut Session,
    tools: &mut ToolState,
    from: [i64; 2],
    through: &[[i64; 2]],
) -> Result<Action, String> {
    press(session, tools, from)?;
    let generation = session.generation();
    for &at in through {
        tools.extend_stroke(&floor_cell(at), generation).unwrap();
    }
    tools
        .finish_line_stroke(
            session.history().document().world(),
            session.catalog(),
            generation,
            false,
        )
        .map(Option::unwrap)
}
/// The cells of the `terrain.set` on `height` a dry run of `action`
/// prepares, with their (before, after) heights, in order.
fn prepared(
    session: &mut Session,
    action: Action,
) -> Result<Vec<([i64; 2], i32, i32)>, SessionError> {
    session.dry_run(action, |prepared| {
        let sealed: Value = serde_json::from_str(prepared.change.sealed()).unwrap();
        let operations = sealed["operations"].as_array().unwrap();
        assert_eq!(operations.len(), 1);
        assert_eq!(operations[0]["grid"], "height");
        operations[0]["cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|cell| {
                let int = |value: &Value| i32::try_from(value.as_i64().unwrap()).unwrap();
                (
                    [
                        cell["at"][0].as_i64().unwrap(),
                        cell["at"][1].as_i64().unwrap(),
                    ],
                    int(&cell["expect"]),
                    int(&cell["value"]),
                )
            })
            .collect()
    })
}

#[test]
fn a_ramp_records_both_sampled_ends_the_radius_and_keep_walkable() {
    // Without movement limits the toggle does not apply.
    let (_dir, mut session) = fixture_with(|_| {});
    let mut tools = line_tools(SculptTool::Ramp, 8, 1);
    assert!(tools.keep_walkable());
    let action = gesture(&mut session, &mut tools, [1, 1], &[[3, 2], [6, 4]]).unwrap();
    assert_eq!(
        action,
        Action::RampHeights {
            plane: "main".into(),
            layer: 0,
            from: [1, 1],
            // Only the last sample counts; the step plays no part.
            to: [6, 4],
            radius: 1,
            from_height: 0,
            to_height: 2,
            check_walkable: false,
            expected: revision(&session),
        }
    );
    assert!(tools.line_stroke().is_none() && !tools.stroking());
    // With movement limits, the toggle as set at the press.
    for on in [true, false] {
        let (_dir, mut session) = fixture_with(|root| movement(root, 2));
        let mut tools = line_tools(SculptTool::Ramp, 1, 0);
        tools.set_keep_walkable(on);
        let Action::RampHeights {
            check_walkable,
            radius,
            from_height,
            to_height,
            ..
        } = gesture(&mut session, &mut tools, [0, 0], &[[7, 0]]).unwrap()
        else {
            panic!("a ramp");
        };
        assert_eq!(
            (check_walkable, radius, from_height, to_height),
            (on, 0, 0, 7)
        );
    }
}

#[test]
fn a_cliff_records_its_top_the_step_below_and_the_side_chosen_at_the_press() {
    let (_dir, mut session) = fixture_with(|_| {});
    let mut tools = line_tools(SculptTool::Cliff, 8, 2);
    // Left by default; I switches.
    assert_eq!(tools.cliff_drop(), Side::Left);
    let action = gesture(&mut session, &mut tools, [4, 1], &[[4, 5]]).unwrap();
    assert_eq!(
        action,
        Action::CliffHeights {
            plane: "main".into(),
            layer: 0,
            from: [4, 1],
            to: [4, 5],
            radius: 2,
            drop: Side::Left,
            top: 3,
            bottom: -5,
            expected: revision(&session),
        }
    );
    assert_eq!(tools.toggle_cliff_drop(), Side::Right);
    tools.set_sculpt_step(1).unwrap();
    press(&mut session, &mut tools, [2, 3]).unwrap();
    // A switch during the gesture is for the next one.
    tools.toggle_cliff_drop();
    let Some(line) = tools.line_stroke() else {
        panic!("a running gesture");
    };
    assert_eq!(
        line.shape(),
        LineShape::Cliff {
            top: -1,
            bottom: -2,
            drop: Side::Right
        }
    );
    assert!(line.is_point());
    assert!(tools.stroking());
    assert!(tools.cancel_stroke());
    assert!(!tools.stroking());
    assert_eq!(tools.cliff_drop(), Side::Left);
}

#[test]
fn samples_are_refused_without_a_chunk_or_outside_the_range() {
    // A view over chunk 0_0 and chunk 1_0, which does not exist; (30, 2)
    // stands at 30, outside the range.
    let (_dir, mut session) = fixture_with(|root| {
        set_heights(root, |at| if at == [30, 2] { 30 } else { 0 });
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["view"]["bounds"] = json!([28, 0, 8, 6]);
        });
    });
    for (tool, name) in [(SculptTool::Ramp, "Ramp"), (SculptTool::Cliff, "Cliff")] {
        let mut tools = line_tools(tool, 8, 1);
        assert_eq!(
            press(&mut session, &mut tools, [30, 2]).unwrap_err(),
            format!(
                "{name} refused: tile (30, 2) has height 30, outside the granted range -16 to 16; start on a tile inside it."
            )
        );
        assert_eq!(
            press(&mut session, &mut tools, [33, 1]).unwrap_err(),
            format!("{name} needs a starting tile with ground: tile (33, 1) has no map chunk.")
        );
        assert!(!tools.stroking());
    }
    // A ramp's end is sampled at the release, refused the same way, and
    // the gesture ends with nothing recorded.
    let mut tools = line_tools(SculptTool::Ramp, 8, 1);
    for (end, words) in [
        (
            [30, 2],
            "Ramp refused: tile (30, 2) has height 30, outside the granted range -16 to 16; end on a tile inside it.",
        ),
        (
            [33, 1],
            "Ramp needs an end tile with ground: tile (33, 1) has no map chunk.",
        ),
    ] {
        assert_eq!(
            gesture(&mut session, &mut tools, [29, 1], &[end]).unwrap_err(),
            words
        );
        assert!(!tools.stroking());
    }
    // A cliff samples nothing at the release: its end may lie anywhere in
    // the view, the missing chunk's cells being left out by the engine.
    let mut tools = line_tools(SculptTool::Cliff, 8, 1);
    let action = gesture(&mut session, &mut tools, [29, 1], &[[33, 1]]).unwrap();
    assert!(matches!(
        action,
        Action::CliffHeights {
            top: 0,
            bottom: -8,
            ..
        }
    ));
    assert!(session.dry_run(action, |_| ()).is_ok());
}

#[test]
fn the_engines_preview_is_what_the_release_dispatches() {
    let (_dir, mut session) = fixture_with(|root| movement(root, 2));
    // A walkable ramp, a ramp too steep to walk, and cliffs either way.
    let mut ramp = line_tools(SculptTool::Ramp, 8, 1);
    let gentle = gesture(&mut session, &mut ramp, [0, 0], &[[7, 3]]).unwrap();
    let steep = {
        let mut tools = line_tools(SculptTool::Ramp, 8, 1);
        // From 0 at (2, 2) to 7 at (7, 0): too steep only kept walkable.
        gesture(&mut session, &mut tools, [2, 2], &[[7, 0]]).unwrap()
    };
    let mut cliffs = Vec::new();
    for side in [Side::Left, Side::Right] {
        let mut tools = line_tools(SculptTool::Cliff, 8, 1);
        if tools.cliff_drop() != side {
            tools.toggle_cliff_drop();
        }
        cliffs.push(gesture(&mut session, &mut tools, [1, 1], &[[6, 4]]).unwrap());
    }
    for action in [gentle, steep].into_iter().chain(cliffs) {
        let preview = match &action {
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
            } => session.ramp_changes(
                plane,
                *layer,
                &tilewright_editor_ui::ramp::Ramp {
                    from: *from,
                    to: *to,
                    radius: *radius,
                    from_height: *from_height,
                    to_height: *to_height,
                },
                *check_walkable,
                *expected,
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
            } => session.cliff_changes(
                plane,
                *layer,
                &tilewright_editor_ui::cliff::Cliff {
                    from: *from,
                    to: *to,
                    radius: *radius,
                    drop: *drop,
                    top: *top,
                    bottom: *bottom,
                },
                *expected,
            ),
            _ => unreachable!(),
        };
        let dispatched = prepared(&mut session, action.clone());
        match (preview, dispatched) {
            (Ok(preview), Ok(dispatched)) => {
                assert!(!preview.is_empty());
                assert_eq!(preview, dispatched, "{action:?}");
            }
            (Err(preview), Err(dispatched)) => {
                assert_eq!(preview.code(), dispatched.code());
                assert_eq!(preview.message(), dispatched.message());
            }
            (preview, dispatched) => panic!("{preview:?} against {dispatched:?}"),
        }
    }
}

#[test]
fn a_steep_ramp_is_refused_only_while_kept_walkable() {
    // Heights 3x along row 1 and 0 elsewhere: from 0 at (0, 1) to 15 at
    // (5, 1) rises 3 a tile, more than a max_step of 1.
    let (_dir, mut session) = fixture_with(|root| {
        set_heights(root, |[x, y]| {
            if y == 1 {
                i32::try_from(3 * x).unwrap().min(MAX)
            } else {
                0
            }
        });
        movement(root, 1);
    });
    for on in [true, false] {
        let mut tools = line_tools(SculptTool::Ramp, 8, 1);
        tools.set_keep_walkable(on);
        let action = gesture(&mut session, &mut tools, [0, 1], &[[5, 1]]).unwrap();
        assert!(matches!(
            action,
            Action::RampHeights {
                from_height: 0,
                to_height: 15,
                ..
            }
        ));
        let result = session.dry_run(action, |_| ());
        if on {
            assert_eq!(
                result.unwrap_err().message(),
                "ramp too steep to walk: the side edge from (0, 0) at height 0 to (1, 0) at height 3 rises 3, more than the profile's movement.max_step 1; the ramp rises 15 between ends 5 tiles apart along x or y; with its ends at least 15 tiles apart along x or y it would pass"
            );
        } else {
            result.unwrap();
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_released_gesture_publishes_and_undoes_as_one_step() {
    let (dir, mut session) = fixture_with(|_| {});
    let original = fs::read(dir.path().join(CHUNK)).unwrap();
    let mut records = Records::default();
    let mut tools = line_tools(SculptTool::Cliff, 8, 1);
    let action = gesture(&mut session, &mut tools, [1, 0], &[[1, 5]]).unwrap();
    let changes: BTreeMap<[i64; 2], i32> = prepared(&mut session, action.clone())
        .unwrap()
        .into_iter()
        .map(|(at, _, after)| (at, after))
        .collect();
    session.dispatch(action, &mut records).unwrap();
    assert_eq!(session.history().depths(), (1, 0));
    let plane = &session.world().planes()["main"];
    for (&[x, y], &after) in &changes {
        assert_eq!(
            tilewright_editor_ui::heights::cell_height(plane, 0, x, y),
            Some(after)
        );
    }
    session.dispatch(Action::Undo, &mut records).unwrap();
    assert_eq!(session.history().depths(), (0, 1));
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), original);
}

#[test]
fn a_gesture_ends_on_one_tile_a_changed_frame_a_pause_or_a_cancel() {
    let (_dir, mut session) = fixture_with(|_| {});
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
        let mut tools = line_tools(tool, 8, 1);
        // Released on the pressed tile: refused in the tool's words.
        assert_eq!(
            gesture(&mut session, &mut tools, [2, 2], &[]).unwrap_err(),
            words
        );
        assert!(!tools.stroking());
        // A sample from another frame ends the gesture.
        press(&mut session, &mut tools, [2, 2]).unwrap();
        let generation = session.generation();
        assert!(
            tools
                .extend_stroke(&floor_cell([5, 2]), generation + 1)
                .is_err()
        );
        assert!(!tools.stroking());
        // A release from another frame, or while paused, prepares nothing.
        for (frame, paused) in [(generation + 1, false), (generation, true)] {
            press(&mut session, &mut tools, [2, 2]).unwrap();
            tools
                .extend_stroke(&floor_cell([5, 2]), generation)
                .unwrap();
            assert!(
                tools
                    .finish_line_stroke(
                        session.history().document().world(),
                        session.catalog(),
                        frame,
                        paused,
                    )
                    .is_err()
            );
            assert!(!tools.stroking());
        }
        // A press while paused begins nothing.
        let key = session.selection().unwrap().clone();
        let inspected = inspector::inspect(
            session.world(),
            session.catalog(),
            session.selection(),
            session.generation(),
            revision(&session),
        );
        assert!(tools.begin_line_stroke(&inspected, &key, true, 0).is_err());
        assert!(!tools.stroking());
        // Leaving the mode ends a running gesture.
        press(&mut session, &mut tools, [2, 2]).unwrap();
        tools.set_mode(ToolMode::Terrain);
        assert!(!tools.stroking());
        tools.set_mode(ToolMode::Sculpt);
    }
}
