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
fn a_cliff_records_its_top_and_the_low_side_sampled_just_across_the_line() {
    // Heights x - y.
    let (_dir, mut session) = fixture_with(|_| {});
    let expected = revision(&session);
    let cliff = |from, to, drop, top, bottom, radius| Action::CliffHeights {
        plane: "main".into(),
        layer: 0,
        from,
        to,
        radius,
        drop,
        top,
        bottom,
        expected,
    };
    // Left by default; I switches. The step plays no part.
    for step in [1, 8] {
        let mut tools = line_tools(SculptTool::Cliff, step, 2);
        assert_eq!(tools.cliff_drop(), Side::Left);
        assert_eq!(tools.toggle_cliff_drop(), Side::Right);
        // Drawn toward growing y, its right is toward smaller x: (3, 1),
        // at 2, below the top 3 at (4, 1).
        let action = gesture(&mut session, &mut tools, [4, 1], &[[4, 5]]).unwrap();
        assert_eq!(action, cliff([4, 1], [4, 5], Side::Right, 3, 2, 2));
        // A 45° line: of (1, 2) and (2, 3), both one step right of the
        // line from (2, 2) to (5, 5), the one along the line toward its
        // end: (2, 3) at -1.
        let action = gesture(&mut session, &mut tools, [2, 2], &[[5, 5]]).unwrap();
        assert_eq!(action, cliff([2, 2], [5, 5], Side::Right, 0, -1, 2));
    }
    // Drawn toward growing x, its right is toward growing y: (2, 3) at
    // -1 below (2, 2) at 0; its left, (2, 1) at 1, is above it.
    let mut tools = line_tools(SculptTool::Cliff, 8, 1);
    let words = "The low side is not lower than the top edge: tile (2, 1), just across the line, stands at 1 and the top at 0. Lower it first, or use Flatten.";
    assert_eq!(
        gesture(&mut session, &mut tools, [2, 2], &[[6, 2]]).unwrap_err(),
        words
    );
    assert!(!tools.stroking());
    tools.toggle_cliff_drop();
    let action = gesture(&mut session, &mut tools, [2, 2], &[[6, 2]]).unwrap();
    assert_eq!(action, cliff([2, 2], [6, 2], Side::Right, 0, -1, 1));
    // Higher ground across the line is refused too: (4, 1) to (4, 5)
    // dropping left samples (5, 1) at 4, above the top 3.
    tools.toggle_cliff_drop();
    assert_eq!(
        gesture(&mut session, &mut tools, [4, 1], &[[4, 5]]).unwrap_err(),
        "The low side is not lower than the top edge: tile (5, 1), just across the line, stands at 4 and the top at 3. Lower it first, or use Flatten."
    );
    // A switch during the gesture is for the next one.
    press(&mut session, &mut tools, [2, 3]).unwrap();
    tools.toggle_cliff_drop();
    let Some(line) = tools.line_stroke() else {
        panic!("a running gesture");
    };
    assert_eq!(
        line.shape(),
        LineShape::Cliff {
            top: -1,
            drop: Side::Left
        }
    );
    assert!(line.is_point());
    assert!(tools.cancel_stroke());
    assert!(!tools.stroking());
    assert_eq!(tools.cliff_drop(), Side::Right);
}

#[test]
fn just_across_the_line_is_one_side_neighbour_for_every_direction() {
    use line_stroke::across;
    // The amendment's worked examples.
    assert_eq!(across([2, 2], [6, 2], Side::Left), Some([2, 1]));
    assert_eq!(across([2, 2], [6, 2], Side::Right), Some([2, 3]));
    assert_eq!(across([2, 2], [5, 5], Side::Left), Some([3, 2]));
    assert_eq!(across([2, 2], [5, 5], Side::Right), Some([2, 3]));
    assert_eq!(across([2, 2], [7, 4], Side::Left), Some([2, 1]));
    assert_eq!(across([2, 2], [3, 6], Side::Left), Some([3, 2]));
    assert_eq!(across([2, 2], [7, 4], Side::Right), Some([2, 3]));
    assert_eq!(across([2, 2], [3, 6], Side::Right), Some([1, 2]));
    assert_eq!(across([2, 2], [2, 2], Side::Left), None);
    // A neighbour past the i64 range: no tile at all.
    assert_eq!(across([i64::MAX, 0], [i64::MAX, 5], Side::Left), None);
    // Every direction: a side neighbour, strictly on the chosen side,
    // none farther from the line, and the two sides never the same tile.
    let from = [0_i64, 0];
    for dx in -9..=9_i64 {
        for dy in -9..=9_i64 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let cross = |[x, y]: [i64; 2]| dx * y - dy * x;
            let picks: Vec<[i64; 2]> = [Side::Left, Side::Right]
                .into_iter()
                .map(|side| {
                    let at = across(from, [dx, dy], side).unwrap();
                    assert_eq!(at[0].abs() + at[1].abs(), 1, "{at:?}");
                    let low = |c: i64| if side == Side::Left { c < 0 } else { c > 0 };
                    assert!(low(cross(at)), "{dx} {dy} {side:?}");
                    let along = |[x, y]: [i64; 2]| dx * x + dy * y;
                    for other in [[0, -1], [1, 0], [0, 1], [-1, 0]] {
                        if low(cross(other)) && other != at {
                            assert!(cross(other).abs() <= cross(at).abs());
                            // A tie, on a 45° line only, goes to the one
                            // farther along the line; the two always differ.
                            if cross(other).abs() == cross(at).abs() {
                                assert_eq!(dx.abs(), dy.abs());
                                assert!(along(other) < along(at), "{dx} {dy} {side:?}");
                            }
                        }
                    }
                    at
                })
                .collect();
            assert_ne!(picks[0], picks[1]);
        }
    }
}

#[test]
fn a_small_sampled_drop_is_refused_as_a_step() {
    // Heights -y under steps of at most 2: one row down is a drop of 1.
    let (_dir, mut session) = fixture_with(|root| {
        set_heights(root, |[_, y]| -i32::try_from(y).unwrap());
        movement(root, 2);
    });
    let mut tools = line_tools(SculptTool::Cliff, 8, 1);
    tools.toggle_cliff_drop();
    let action = gesture(&mut session, &mut tools, [1, 1], &[[6, 1]]).unwrap();
    assert!(matches!(
        action,
        Action::CliffHeights {
            top: -1,
            bottom: -2,
            ..
        }
    ));
    assert_eq!(
        session.dry_run(action, |_| ()).unwrap_err().message(),
        "a cliff drop of 1 (top -1, bottom -2) is at most the profile's movement.max_step 2, so it can be walked: that is a step; use Flatten"
    );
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
    // A cliff's low side is sampled just across the line, refused the
    // same way: drawn down from (31, 2) its right is (30, 2), at 30;
    // drawn down from (31, 1) its left is (32, 1), without a chunk.
    let mut tools = line_tools(SculptTool::Cliff, 8, 1);
    tools.toggle_cliff_drop();
    assert_eq!(
        gesture(&mut session, &mut tools, [31, 2], &[[31, 5]]).unwrap_err(),
        "Cliff refused: tile (30, 2), just across the line on its low side, has height 30, outside the granted range -16 to 16; draw the cliff where the low side is inside it."
    );
    tools.toggle_cliff_drop();
    assert_eq!(
        gesture(&mut session, &mut tools, [31, 1], &[[31, 4]]).unwrap_err(),
        "Cliff needs ground just across the line on its low side: tile (32, 1) has no map chunk."
    );
    assert!(!tools.stroking());
}

#[test]
#[allow(clippy::too_many_lines)]
fn the_engines_preview_is_what_the_release_dispatches() {
    let (_dir, mut session) = fixture_with(|root| movement(root, 2));
    // Two ramps, both checked walkable, and cliffs either way.
    let mut ramp = line_tools(SculptTool::Ramp, 8, 1);
    let gentle = gesture(&mut session, &mut ramp, [0, 0], &[[7, 3]]).unwrap();
    let steep = {
        let mut tools = line_tools(SculptTool::Ramp, 8, 1);
        // From 0 at (2, 2) to 7 at (7, 0), steeper, still within max_step 2.
        gesture(&mut session, &mut tools, [2, 2], &[[7, 0]]).unwrap()
    };
    // Cliffs over heights -4y, rows falling toward growing y: east
    // dropping right, west dropping left, and 45° lines dropping right
    // and left, each sampling the row below at -8 under the top -4 at (·, 1).
    let (_cliff_dir, mut cliff_session) = fixture_with(|root| {
        set_heights(root, |[_, y]| -4 * i32::try_from(y).unwrap());
        movement(root, 2);
    });
    let mut cliffs = Vec::new();
    for (from, to, side) in [
        ([1, 1], [6, 1], Side::Right),
        ([6, 1], [1, 1], Side::Left),
        ([1, 1], [5, 5], Side::Right),
        // A 45° line dropping left: of (6, 1) and (5, 2), the one farther
        // along the line toward (1, 5) is (5, 2), in the row below.
        ([5, 1], [1, 5], Side::Left),
    ] {
        let mut tools = line_tools(SculptTool::Cliff, 8, 1);
        if tools.cliff_drop() != side {
            tools.toggle_cliff_drop();
        }
        let action = gesture(&mut cliff_session, &mut tools, from, &[to]).unwrap();
        assert!(matches!(
            action,
            Action::CliffHeights {
                top: -4,
                bottom: -8,
                ..
            }
        ));
        cliffs.push(action);
    }
    let mut compared = 0;
    let actions: Vec<(Action, bool)> = [(gentle, false), (steep, false)]
        .into_iter()
        .chain(cliffs.into_iter().map(|action| (action, true)))
        .collect();
    for (action, on_cliffs) in actions {
        let session = if on_cliffs {
            &mut cliff_session
        } else {
            &mut session
        };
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
        let dispatched = prepared(session, action.clone());
        match (preview, dispatched) {
            (Ok(preview), Ok(dispatched)) => {
                assert!(!preview.is_empty());
                assert_eq!(preview, dispatched, "{action:?}");
                compared += 1;
            }
            (Err(preview), Err(dispatched)) => {
                assert_eq!(preview.code(), dispatched.code());
                assert_eq!(preview.message(), dispatched.message());
            }
            (preview, dispatched) => panic!("{preview:?} against {dispatched:?}"),
        }
    }
    // Both ramps and the four cliffs are drawn, so each compares cells.
    assert_eq!(compared, 6);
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
    // Drawn toward growing y, its right samples (0, 0) at 0, below the top
    // 1 at (1, 0).
    tools.toggle_cliff_drop();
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

#[test]
fn a_brush_stroke_and_a_line_gesture_never_run_together() {
    let (_dir, mut session) = fixture_with(|_| {});
    let mut tools = line_tools(SculptTool::Ramp, 8, 1);
    press(&mut session, &mut tools, [2, 2]).unwrap();
    // Choosing the same tool again keeps the gesture; another ends it.
    tools.set_sculpt_tool(SculptTool::Ramp);
    assert!(tools.line_stroke().is_some());
    tools.set_sculpt_tool(SculptTool::Raise);
    assert!(tools.line_stroke().is_none() && !tools.stroking());
    // Beginning a brush stroke also clears any gesture; that path cannot
    // be reached through choosing tools or modes, which end the gesture
    // first, so it is a defence and not tested here.
}

#[test]
fn which_shelf_a_turn_samples_follows_the_second_drag_alone() {
    use line_stroke::across;
    use tilewright_editor_ui::cliff::low;
    use tilewright_editor_ui::corridor::Axis;
    // Where `at` lies on a first cliff from `from` to `to` dropping left:
    // its bottom shelf, its top shelf, or outside its span.
    let shelf = |from: [i64; 2], to: [i64; 2], at: [i64; 2]| {
        let axis = Axis::new(from, to).unwrap();
        match (axis.spans(at), low(axis, Side::Left, at)) {
            (false, _) => "beyond",
            (true, true) => "bottom",
            (true, false) => "top",
        }
    };
    // After (0, 0) to (10, 0), dropping left: up to 45° the bottom shelf,
    // sharper the top, on the line.
    for (to, sample, on) in [
        ([20, -3], [10, -1], "bottom"),
        ([14, -4], [10, -1], "bottom"),
        ([12, -4], [9, 0], "top"),
    ] {
        assert_eq!(across([10, 0], to, Side::Left), Some(sample), "{to:?}");
        assert_eq!(shelf([0, 0], [10, 0], sample), on, "{to:?}");
    }
    // After slanted first cliffs the threshold moves with the slope.
    for (first, to, sample, on) in [
        ([4, 2], [4, -4], [3, 2], "top"),
        ([11, 1], [21, -8], [11, 0], "bottom"),
        ([4, 7], [10, 14], [5, 7], "beyond"),
    ] {
        assert_eq!(across(first, to, Side::Left), Some(sample), "{first:?}");
        assert_eq!(shelf([0, 0], first, sample), on, "{first:?}");
    }
}
