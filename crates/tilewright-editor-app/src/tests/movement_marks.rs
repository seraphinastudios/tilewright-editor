// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The height tint's slope and fall marks, their legend and the
//! inspector's movement lines, on the CPU scene path: they follow World's
//! movement rule, show only with the tint, and refresh after raise, lower,
//! flatten, undo, and a chunk that becomes empty or gains content again.
//! Every world is a temporary copy of the MIT neutral sample with generated
//! heights and a profile `movement`; the committed sample has neither.
// Colours are copied, never computed, so they compare exactly.
#![allow(clippy::float_cmp)]
use super::acknowledge_ui;
use super::proposal::edit_json;
use super::sculpt_mode::{drag, heights, release, sculpt_application, wide_isometric};
use super::zones::{key, route, sidebar_texts, zone_application};
use crate::prototype::Application;
use crate::workspace_render::{BLOCKED_MARK, CellShape, FALL_MARK, side_strip};
use sdl3::keyboard::Keycode;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use tilewright_editor_preview::SelectionKey;
use tilewright_editor_ui::Action;
use tilewright_editor_ui::brush::{Brush, BrushShape};
use tilewright_editor_ui::movement::{MARK_KEY, NO_MARKS, NO_MOVEMENT, Side, Sides};
use tilewright_editor_ui::tools::SculptTool;
use tilewright_scene::Quad;
use tilewright_source::Move;

/// The profile's movement limits.
fn rule(root: &Path, max_step: u32, fall_unit: u32) {
    edit_json(root, "profile/profile.jsonc", |profile| {
        profile["movement"] = json!({"max_step": max_step, "fall_unit": fall_unit});
    });
}

/// A cliff of 20 east of x = 3 in the main chunk, under max step 12 and
/// fall unit 10: in the 8 x 6 view, every (3, y) is blocked toward x + 1
/// and every (4, y) a fall of 2 toward x - 1.
fn cliff(root: &Path) {
    heights(root, -64, 64, |x, _| if x >= 4 { 20 } else { 0 });
    rule(root, 12, 10);
}

/// The marked sides of the view, as the frame's marks are built from.
fn marked(app: &Application) -> BTreeMap<[i64; 2], Sides> {
    tilewright_editor_ui::movement::marks(&app.movement_view().1)
}

/// The mark quads of the frame being shown.
fn mark_quads(app: &mut Application) -> Vec<Quad> {
    app.refresh_ui();
    crate::prototype::movement_marks(app)
}

fn select(app: &mut Application, x: i64, y: i64) {
    app.action(Action::Select {
        generation: app.view.frame_revision,
        key: SelectionKey::Cell {
            plane: "main".into(),
            layer: 0,
            grid: "floor".into(),
            x,
            y,
        },
    })
    .unwrap();
}

fn moves(app: &mut Application) -> Vec<String> {
    sidebar_texts(app)
        .into_iter()
        .filter(|text| text.starts_with("Moves"))
        .collect()
}

/// The single-cell brush, so a stroke changes the one tile it starts on.
fn one_cell(app: &mut Application) {
    app.tools.set_brush(Brush {
        shape: BrushShape::Square,
        radius: 0,
    });
    acknowledge_ui(app);
}

fn accept(app: &mut Application) {
    acknowledge_ui(app);
    route(app, &key(Keycode::Return)).unwrap();
    assert!(app.session.history().pending().is_none());
}

#[test]
fn marks_show_with_the_tint_and_follow_the_rule() {
    let (_temporary, mut app) = zone_application(cliff);
    // Off with the tint: no marks, and no legend.
    assert!(mark_quads(&mut app).is_empty());
    assert!(!sidebar_texts(&mut app).contains(&MARK_KEY.to_owned()));
    route(&mut app, &key(Keycode::H)).unwrap();
    let marks = marked(&app);
    assert_eq!(marks.len(), 12, "{marks:?}");
    for y in 0..6 {
        assert_eq!(
            marks[&[3, y]],
            [
                Some(Move::Blocked),
                Some(Move::Step),
                Some(Move::Step),
                (y > 0).then_some(Move::Step),
            ],
            "y - 1 of row 0 is in a missing chunk"
        );
        assert_eq!(marks[&[4, y]][Side::MinusX.index()], Some(Move::Fall(2)));
    }
    // One strip per marked side: light on the high side, dark on the low.
    let quads = mark_quads(&mut app);
    assert_eq!(quads.len(), 12);
    assert_eq!(quads.iter().filter(|q| q.color == FALL_MARK).count(), 6);
    assert_eq!(quads.iter().filter(|q| q.color == BLOCKED_MARK).count(), 6);
    assert!(quads.iter().all(|quad| !quad.pickable));
    // Each blocked strip lies along the right edge of its top-down tile,
    // against the fall strip along the left edge of the next one.
    let xs = |color| {
        let mut found: Vec<f32> = quads
            .iter()
            .filter(|quad| quad.color == color)
            .map(|quad| quad.positions[0][0])
            .collect();
        found.dedup();
        found
    };
    assert_eq!(xs(BLOCKED_MARK).len(), 1);
    assert_eq!(xs(BLOCKED_MARK), xs(FALL_MARK));
    // Above every World quad, like badges.
    let world = app.prepared.scene.quads();
    let top = world
        .iter()
        .map(|quad| (quad.depth, quad.painter_order))
        .max();
    assert!(
        quads
            .iter()
            .all(|quad| Some((quad.depth, quad.painter_order)) > top)
    );
    let texts = sidebar_texts(&mut app);
    let legend = texts
        .iter()
        .position(|text| text == "Max step 12, fall unit 10")
        .unwrap_or_else(|| panic!("{texts:?}"));
    assert_eq!(texts[legend + 1], MARK_KEY);
    assert_eq!(texts[legend + 2], "Largest fall in view: 2");
    // The inspector names each side.
    select(&mut app, 4, 2);
    assert_eq!(
        moves(&mut app),
        ["Moves x+1 step, x-1 fall 2", "Moves y+1 step, y-1 step"]
    );
    select(&mut app, 3, 0);
    assert_eq!(
        moves(&mut app),
        ["Moves x+1 blocked, x-1 step", "Moves y+1 step, y-1 none"]
    );
    // H hides them again.
    route(&mut app, &key(Keycode::H)).unwrap();
    assert!(mark_quads(&mut app).is_empty());
}

#[test]
fn a_profile_without_movement_shows_no_marks_and_says_so_once() {
    let (_temporary, mut app) =
        zone_application(|root| heights(root, -64, 64, |x, _| if x >= 4 { 20 } else { 0 }));
    route(&mut app, &key(Keycode::H)).unwrap();
    assert!(marked(&app).is_empty());
    assert!(mark_quads(&mut app).is_empty());
    let texts = sidebar_texts(&mut app);
    assert_eq!(
        texts.iter().filter(|text| *text == NO_MOVEMENT).count(),
        1,
        "{texts:?}"
    );
    select(&mut app, 4, 2);
    assert!(moves(&mut app).is_empty());
    assert!(sidebar_texts(&mut app).contains(&"Height: 20".to_owned()));
}

#[test]
fn a_flat_view_says_nothing_is_marked() {
    let (_temporary, mut app) = zone_application(|root| {
        heights(root, -64, 64, |_, _| 0);
        rule(root, 0, 1);
    });
    route(&mut app, &key(Keycode::H)).unwrap();
    assert!(mark_quads(&mut app).is_empty());
    let texts = sidebar_texts(&mut app);
    assert!(texts.contains(&"Max step 0, fall unit 1".to_owned()));
    assert!(texts.contains(&NO_MARKS.to_owned()), "{texts:?}");
}

#[test]
fn marks_refresh_after_raise_lower_undo_and_redo() {
    let (_temporary, mut app) = sculpt_application(|root| {
        heights(root, -64, 64, |_, _| 0);
        rule(root, 4, 4);
    });
    one_cell(&mut app);
    assert!(marked(&app).is_empty());
    // Raise (2, 2) by 8: a fall of 2 on each of its sides, each neighbour
    // blocked toward it, while the change is reviewed and once accepted.
    route(&mut app, &key(Keycode::_8)).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [2, 2], &[]);
    release(&mut app, [2, 2]).unwrap();
    let raised = |app: &Application| {
        let marks = marked(app);
        assert_eq!(marks.len(), 5, "{marks:?}");
        assert_eq!(marks[&[2, 2]], [Some(Move::Fall(2)); 4]);
        for side in Side::ALL {
            let [x, y] = side.neighbour([2, 2]).unwrap();
            let back = match side {
                Side::PlusX => Side::MinusX,
                Side::MinusX => Side::PlusX,
                Side::PlusY => Side::MinusY,
                Side::MinusY => Side::PlusY,
            };
            assert_eq!(marks[&[x, y]][back.index()], Some(Move::Blocked));
        }
    };
    raised(&app);
    assert_eq!(mark_quads(&mut app).len(), 8);
    accept(&mut app);
    raised(&app);
    // Lower it back: no mark is left.
    route(&mut app, &key(Keycode::F)).unwrap();
    assert_eq!(app.tools.sculpt_tool(), SculptTool::Lower);
    acknowledge_ui(&mut app);
    drag(&mut app, [2, 2], &[]);
    release(&mut app, [2, 2]).unwrap();
    assert!(marked(&app).is_empty());
    accept(&mut app);
    assert!(mark_quads(&mut app).is_empty());
    // Undo brings the raise back, redo takes it away.
    route(&mut app, &key(Keycode::Z)).unwrap();
    raised(&app);
    accept(&mut app);
    route(&mut app, &key(Keycode::Y)).unwrap();
    assert!(marked(&app).is_empty());
}

#[test]
fn flatten_clears_the_marks_of_the_tiles_it_levels() {
    let (_temporary, mut app) = sculpt_application(cliff);
    route(&mut app, &key(Keycode::F)).unwrap();
    route(&mut app, &key(Keycode::F)).unwrap();
    assert_eq!(app.tools.sculpt_tool(), SculptTool::Flatten);
    acknowledge_ui(&mut app);
    assert_eq!(marked(&app).len(), 12);
    // The 3 x 3 brush from (2, 2) to (5, 2) levels rows 1 to 3 to 0 up to
    // x = 6: the cliff there moves to between x = 6 and x = 7.
    drag(&mut app, [2, 2], &[[3, 2], [4, 2], [5, 2]]);
    release(&mut app, [5, 2]).unwrap();
    let marks = marked(&app);
    let judged = app.movement_view().1;
    for y in [0, 4, 5] {
        assert_eq!(marks[&[3, y]][Side::PlusX.index()], Some(Move::Blocked));
    }
    for y in 1..4 {
        // The old cliff edge is level now.
        assert_eq!(judged[&[3, y]][Side::PlusX.index()], Some(Move::Step));
        assert_eq!(judged[&[4, y]][Side::MinusX.index()], Some(Move::Step));
        assert_eq!(marks[&[6, y]][Side::PlusX.index()], Some(Move::Blocked));
        assert_eq!(marks[&[7, y]][Side::MinusX.index()], Some(Move::Fall(2)));
    }
    // Where the levelled rows meet the cliff rows, the edges along y mark.
    assert_eq!(marks[&[5, 1]][Side::MinusY.index()], Some(Move::Blocked));
    assert_eq!(marks[&[5, 0]][Side::PlusY.index()], Some(Move::Fall(2)));
}

/// The view moved to straddle chunks -1 and 0 (x -4 to 3), with chunk -1's
/// ground cleared and one tile, (-1, 1), raised to 8: chunk -1 holds
/// content only through that tile.
fn straddling(root: &Path) {
    heights(root, -64, 64, |_, _| 0);
    rule(root, 4, 4);
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["view"]["bounds"] = json!([-4, 0, 8, 6]);
    });
    edit_json(root, "planes/main/layers/0/-1_0.jsonc", |chunk| {
        let mut rows = vec![vec![0; 32]; 32];
        rows[1][31] = 8;
        chunk["terrain"] = json!({ "height": { "rows": rows } });
        chunk.as_object_mut().unwrap().remove("objects");
    });
}

#[test]
fn edges_vanish_when_a_chunk_becomes_empty_and_return_with_its_content() {
    let (_temporary, mut app) = sculpt_application(straddling);
    one_cell(&mut app);
    let sides = |app: &Application| app.movement_view().1;
    // Chunk -1 is judged: the raised tile falls toward (0, 1), and every
    // other tile of the view's chunk -1 part is judged too.
    let before = sides(&app);
    assert_eq!(before.len(), 48, "every tile of 8 x 6");
    assert_eq!(before[&[-1, 1]][Side::PlusX.index()], Some(Move::Fall(2)));
    assert_eq!(before[&[0, 1]][Side::MinusX.index()], Some(Move::Blocked));
    assert_eq!(before[&[0, 3]][Side::MinusX.index()], Some(Move::Step));
    // Lowering the raised tile to 0 empties chunk -1: none of its edges is
    // judged any more, the border edges of chunk 0 included.
    route(&mut app, &key(Keycode::_8)).unwrap();
    route(&mut app, &key(Keycode::F)).unwrap();
    assert_eq!(app.tools.sculpt_tool(), SculptTool::Lower);
    acknowledge_ui(&mut app);
    drag(&mut app, [-1, 1], &[]);
    release(&mut app, [-1, 1]).unwrap();
    let emptied = |app: &Application| {
        let after = sides(app);
        assert_eq!(after.len(), 24, "only chunk 0's half");
        assert!(after.keys().all(|[x, _]| *x >= 0));
        for y in 0..6 {
            assert_eq!(after[&[0, y]][Side::MinusX.index()], None);
        }
        assert!(marked(app).is_empty());
    };
    emptied(&app);
    accept(&mut app);
    emptied(&app);
    // Undo: the chunk has content again, and its edges come back.
    route(&mut app, &key(Keycode::Z)).unwrap();
    assert_eq!(sides(&app), before);
    accept(&mut app);
    assert_eq!(sides(&app), before);
}

#[test]
fn isometric_marks_lie_along_the_tiles_lower_and_upper_edges() {
    let (_temporary, mut app) = zone_application(|root| {
        cliff(root);
        wide_isometric(root);
    });
    route(&mut app, &key(Keycode::H)).unwrap();
    let quads = mark_quads(&mut app);
    assert_eq!(quads.len(), 12);
    for quad in &quads {
        // The outer edge runs down and to the right: from a diamond's
        // right corner to its lower one (x + 1, blocked) or from its left
        // corner to its upper one (x - 1, fall).
        let [from, to, ..] = quad.positions;
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        if quad.color == BLOCKED_MARK {
            assert!(dx < 0.0 && dy > 0.0, "{quad:?}");
        } else {
            assert!(dx > 0.0 && dy < 0.0, "{quad:?}");
        }
    }
}

#[test]
fn strips_stay_inside_their_tile_and_keep_their_side() {
    for shape in [CellShape::Square, CellShape::Diamond] {
        for (bounds, width) in [
            ([0.0, 0.0, 64.0, 32.0], 2.0_f32),
            ([0.0, 0.0, 8.0, 4.0], 0.5),
        ] {
            let [left, top, right, bottom] = bounds;
            for side in Side::ALL {
                let strip = side_strip(bounds, side, shape).unwrap();
                for [x, y] in strip {
                    assert!((left..=right).contains(&x) && (top..=bottom).contains(&y));
                }
                // The inner edge is `width` from the outer, measured
                // perpendicular to it.
                let [from, to, inner, _] = strip;
                let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
                let distance =
                    ((inner[0] - from[0]) * dy - (inner[1] - from[1]) * dx).abs() / dx.hypot(dy);
                let expected = match shape {
                    CellShape::Square => width.min(2.0),
                    CellShape::Diamond => {
                        let (a, b) = ((right - left) / 2.0, (bottom - top) / 2.0);
                        2.0_f32.min(a * b / a.hypot(b) / 4.0)
                    }
                };
                assert!((distance - expected).abs() < 1e-4, "{shape:?} {side:?}");
            }
        }
        assert!(side_strip([3.0, 3.0, 3.0, 9.0], Side::PlusX, shape).is_none());
    }
}
