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
use super::fixtures::edit_json;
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

/// The last change was saved at once: nothing is held back.
fn saved(app: &Application) {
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
    // Each blocked strip lies along the right edge of its top-down tile, at
    // the x of the fall strip along the left edge of the next one (which is
    // drawn higher, shifted up by its height).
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
    // The raise makes a cliff on purpose: Keep walkable would ease it.
    app.tools.set_keep_walkable(false);
    one_cell(&mut app);
    assert!(marked(&app).is_empty());
    // Raise (2, 2) by 8: a fall of 2 on each of its sides, each neighbour
    // blocked toward it, once the change is saved.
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
    saved(&app);
    raised(&app);
    // Lower it back: no mark is left.
    route(&mut app, &key(Keycode::F)).unwrap();
    assert_eq!(app.tools.sculpt_tool(), SculptTool::Lower);
    acknowledge_ui(&mut app);
    drag(&mut app, [2, 2], &[]);
    release(&mut app, [2, 2]).unwrap();
    assert!(marked(&app).is_empty());
    saved(&app);
    assert!(mark_quads(&mut app).is_empty());
    // Undo brings the raise back, redo takes it away.
    route(&mut app, &key(Keycode::Z)).unwrap();
    raised(&app);
    saved(&app);
    route(&mut app, &key(Keycode::Y)).unwrap();
    assert!(marked(&app).is_empty());
}

#[test]
fn flatten_clears_the_marks_of_the_tiles_it_levels() {
    let (_temporary, mut app) = sculpt_application(cliff);
    // The flatten moves the cliff on purpose: Keep walkable would ease it.
    app.tools.set_keep_walkable(false);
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
    saved(&app);
    emptied(&app);
    // Undo: the chunk has content again, and its edges come back.
    route(&mut app, &key(Keycode::Z)).unwrap();
    assert_eq!(sides(&app), before);
    saved(&app);
    assert_eq!(sides(&app), before);
}

/// A block of height `h` at x >= 4, y >= 3 of the main chunk, under max
/// step 12 and fall unit 10: in the 8 x 6 view, 14 marked sides of 13 tiles, along x
/// and along y.
fn block(root: &Path, h: i64) {
    heights(root, -200, 200, |x, y| if x >= 4 && y >= 3 { h } else { 0 });
    rule(root, 12, 10);
}

/// The drawn edges of tile `tile` in [`Side::ALL`] order, from its cell
/// quads alone: a part vertex whose texture point is the corner (a bent
/// isometric tile's mesh has one at every quarter of the art), or on a
/// tile drawn as one quad, the point between its corners.
fn drawn_edges(app: &Application, tile: [i64; 2], shape: CellShape) -> [[[f32; 2]; 2]; 4] {
    let parts: Vec<&Quad> = app
        .prepared
        .cell_scene
        .quads()
        .iter()
        .filter(|quad| {
            matches!(
                app.prepared.cell_picks.get(&quad.semantic_id),
                Some(SelectionKey::Cell { x, y, .. }) if [*x, *y] == tile
            )
        })
        .collect();
    assert!(!parts.is_empty(), "{tile:?} is drawn");
    let corner = |uv: [f32; 2]| -> [f32; 2] {
        for part in &parts {
            for (at, point) in part.uvs.iter().zip(part.positions) {
                if (at[0] - uv[0]).abs() < 1e-6 && (at[1] - uv[1]).abs() < 1e-6 {
                    return point;
                }
            }
        }
        assert_eq!(parts.len(), 1, "a mesh has the corner {uv:?} as a vertex");
        // One quad drawn with the whole art (a whole zoom): halfway along
        // its sides.
        let [a, b, c, d] = parts[0].positions;
        let mid = |p: [f32; 2], q: [f32; 2]| [f32::midpoint(p[0], q[0]), f32::midpoint(p[1], q[1])];
        match uv {
            [0.5, 0.0] => mid(a, b),
            [1.0, 0.5] => mid(b, c),
            [0.5, 1.0] => mid(c, d),
            [0.0, 0.5] => mid(d, a),
            _ => unreachable!("{uv:?}"),
        }
    };
    let points = match shape {
        CellShape::Square => [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        CellShape::Diamond => [[0.5, 0.0], [1.0, 0.5], [0.5, 1.0], [0.0, 0.5]],
    };
    let [c0, c1, c2, c3] = points.map(corner);
    // PlusX, MinusX, PlusY, MinusY.
    [[c1, c2], [c3, c0], [c2, c3], [c0, c1]]
}

/// Every mark strip of the frame lies on the drawn edge of the side its
/// tile's judgement marks (within half a pixel), in that side's tone, and
/// every marked side has one.
fn assert_strips_on_drawn_edges(app: &mut Application, shape: CellShape, label: &str) {
    let quads = mark_quads(app);
    let marks = marked(app);
    let expected: usize = marks
        .values()
        .map(|sides| {
            sides
                .iter()
                .filter(|side| tilewright_editor_ui::movement::is_mark(**side))
                .count()
        })
        .sum();
    assert_eq!(quads.len(), expected, "{label}");
    let near = |p: [f32; 2], q: [f32; 2]| (p[0] - q[0]).hypot(p[1] - q[1]) <= 0.5;
    for quad in &quads {
        let Some(SelectionKey::Cell { x, y, .. }) = app.prepared.cell_picks.get(&quad.semantic_id)
        else {
            panic!("{label}: a strip of no cell");
        };
        let tile = [*x, *y];
        let edges = drawn_edges(app, tile, shape);
        let [from, to, ..] = quad.positions;
        let side = Side::ALL
            .into_iter()
            .find(|side| {
                let [a, b] = edges[side.index()];
                near(from, a) && near(to, b)
            })
            .unwrap_or_else(|| {
                panic!("{label}: {tile:?} strip {from:?}-{to:?} on no edge {edges:?}")
            });
        let color = match marks[&tile][side.index()] {
            Some(Move::Fall(_)) => FALL_MARK,
            Some(Move::Blocked) => BLOCKED_MARK,
            other => panic!("{label}: {tile:?} {side:?} is {other:?}"),
        };
        assert_eq!(quad.color, color, "{label}: {tile:?} {side:?}");
    }
}

#[test]
fn strips_lie_on_the_drawn_edges_of_flat_and_bent_tiles() {
    type Projection = (&'static str, fn(&Path), CellShape);
    let projections: [Projection; 2] = [
        ("top-down", |_| {}, CellShape::Square),
        ("isometric", wide_isometric, CellShape::Diamond),
    ];
    for (name, projection, shape) in projections {
        for h in [13, 20, 60, 120] {
            for zoom in [1.0_f32, 3.0] {
                let (_temporary, mut app) = zone_application(|root| {
                    block(root, h);
                    projection(root);
                });
                app.view.camera.zoom = zoom;
                app.rebuild().unwrap();
                acknowledge_ui(&mut app);
                route(&mut app, &key(Keycode::H)).unwrap();
                assert_eq!(marked(&app).len(), 13, "{name} {h}: 14 sides of 13 tiles");
                assert_strips_on_drawn_edges(&mut app, shape, &format!("{name} h {h} zoom {zoom}"));
            }
        }
    }
}

#[test]
fn y_side_strips_lie_on_the_top_and_bottom_edges() {
    // The raised (2, 2) of the raise test: its four fall strips on its own
    // four edges, each neighbour's blocked strip on the edge toward it.
    for (projection, shape) in [
        ((|_| {}) as fn(&Path), CellShape::Square),
        (wide_isometric, CellShape::Diamond),
    ] {
        let (_temporary, mut app) = zone_application(|root| {
            heights(root, -64, 64, |x, y| if (x, y) == (2, 2) { 8 } else { 0 });
            rule(root, 4, 4);
            projection(root);
        });
        route(&mut app, &key(Keycode::H)).unwrap();
        assert_strips_on_drawn_edges(&mut app, shape, &format!("{shape:?}"));
        // In both projections the y - 1 edge of (2, 2) is drawn above its
        // y + 1 edge, so a swap of the two sides cannot pass the check above.
        let quads = mark_quads(&mut app);
        let edges = drawn_edges(&app, [2, 2], shape);
        let mid = |[a, b]: [[f32; 2]; 2]| f32::midpoint(a[1], b[1]);
        assert!(mid(edges[Side::MinusY.index()]) < mid(edges[Side::PlusY.index()]));
        assert_eq!(quads.len(), 8);
    }
}

#[test]
fn strips_keep_their_side_and_width() {
    use crate::workspace_render::TileOutline;
    // A 64 x 32 diamond and a 64 x 32 rectangle, and small ones.
    for (corners, centre) in [
        (
            [[32.0, 0.0], [64.0, 16.0], [32.0, 32.0], [0.0, 16.0]],
            [32.0, 16.0],
        ),
        (
            [[0.0, 0.0], [64.0, 0.0], [64.0, 32.0], [0.0, 32.0]],
            [32.0, 16.0],
        ),
        ([[0.0, 0.0], [8.0, 0.0], [8.0, 4.0], [0.0, 4.0]], [4.0, 2.0]),
    ] {
        let outline = TileOutline { corners, centre };
        let edges = [
            (Side::MinusY, corners[0], corners[1]),
            (Side::PlusX, corners[1], corners[2]),
            (Side::PlusY, corners[2], corners[3]),
            (Side::MinusX, corners[3], corners[0]),
        ];
        for (side, a, b) in edges {
            let strip = side_strip(outline, side, 0).unwrap();
            let [from, to, inner, inner_from] = strip;
            assert_eq!([from, to], [a, b], "{side:?}");
            // The inner edge is parallel to the side, `width` inside it
            // (at most 2, a quarter of the centre's distance on small tiles).
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let off = |p: [f32; 2]| ((p[0] - from[0]) * dy - (p[1] - from[1]) * dx) / dx.hypot(dy);
            let into = off(centre).signum();
            let expected = 2.0_f32.min(off(centre).abs() / 4.0);
            for point in [inner, inner_from] {
                let distance = off(point) * into;
                assert!((distance - expected).abs() < 1e-4, "{side:?} {distance}");
            }
        }
        let flat = TileOutline {
            corners: [[3.0, 3.0], [3.0, 9.0], [3.0, 9.0], [3.0, 3.0]],
            centre: [3.0, 6.0],
        };
        assert!(side_strip(flat, Side::PlusX, 0).is_none());
    }
}

/// Two cliffs of 20 under max step 12 and fall unit 10: one where the
/// catalog's 8 x 6 view meets the next window (x = 7 to 8), one inside that
/// window (x = 9 to 10), with ground art across the window (the sample
/// leaves it empty) so its marks draw. `area` is the catalog's edit area;
/// without one it is the catalog's view, and the next window only shows.
fn cliffs_beside(root: &Path, area: Option<serde_json::Value>) {
    heights(root, -64, 64, |x, _| match x {
        ..8 => 0,
        8..10 => 20,
        _ => 40,
    });
    rule(root, 12, 10);
    edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
        let rows = chunk["terrain"]["floor"]["rows"].as_array_mut().unwrap();
        for row in &mut rows[0..6] {
            let mut text: Vec<char> = row.as_str().unwrap().chars().collect();
            text[8..16].fill('g');
            *row = json!(text.into_iter().collect::<String>());
        }
    });
    if let Some(area) = area {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["area"] = area;
        });
    }
}

#[test]
fn marks_follow_the_view_window_into_an_editable_and_a_view_only_window() {
    for (area, editable) in [(Some(json!("plane")), true), (None, false)] {
        let label = format!("edit area {area:?}");
        let (_temporary, mut app) = zone_application(|root| cliffs_beside(root, area.clone()));
        route(&mut app, &key(Keycode::H)).unwrap();
        // At home only the first cliff shows, from its low side: each
        // (7, y) is blocked toward the next window's (8, y).
        let home = marked(&app);
        assert_eq!(home.len(), 6, "{label}: {home:?}");
        for y in 0..6 {
            assert_eq!(home[&[7, y]][Side::PlusX.index()], Some(Move::Blocked));
        }
        assert_eq!(mark_quads(&mut app).len(), 6, "{label}");
        // Pan from centre (4, 3) to (8, 3): the next window of the tiling.
        for _ in 0..4 {
            route(&mut app, &key(Keycode::D)).unwrap();
        }
        let bounds = [8, 0, 8, 6];
        assert_eq!(app.view.bounds, bounds, "{label}");
        assert_eq!(app.session.catalog().view().2, bounds, "{label}");
        assert_eq!(app.session.catalog().editable(), editable, "{label}");
        // Every judged tile lies in the new window, all 48 of it.
        let judged = app.movement_view().1;
        assert_eq!(judged.len(), 48, "{label}");
        assert!(
            judged
                .keys()
                .all(|[x, y]| (8..16).contains(x) && (0..6).contains(y)),
            "{label}: {judged:?}"
        );
        let marks = marked(&app);
        assert_eq!(marks.len(), 18, "{label}: {marks:?}");
        for y in 0..6 {
            // The left border column is judged toward the previous window:
            // a fall of 2 down to (7, y).
            assert_eq!(
                marks[&[8, y]][Side::MinusX.index()],
                Some(Move::Fall(2)),
                "{label}"
            );
            assert_eq!(judged[&[8, y]][Side::PlusX.index()], Some(Move::Step));
            // The cliff inside the window.
            assert_eq!(
                marks[&[9, y]][Side::PlusX.index()],
                Some(Move::Blocked),
                "{label}"
            );
            assert_eq!(
                marks[&[10, y]][Side::MinusX.index()],
                Some(Move::Fall(2)),
                "{label}"
            );
        }
        // And they draw: one strip per marked side, two in three falls.
        let quads = mark_quads(&mut app);
        assert_eq!(quads.len(), 18, "{label}");
        assert_eq!(quads.iter().filter(|q| q.color == FALL_MARK).count(), 12);
        assert_eq!(quads.iter().filter(|q| q.color == BLOCKED_MARK).count(), 6);
        assert_strips_on_drawn_edges(&mut app, CellShape::Square, &label);
    }
}

/// The centre of tile `tile` as drawn: the mean of its cell quads' corners.
fn drawn_centre(app: &Application, tile: [i64; 2]) -> [f32; 2] {
    let points: Vec<[f32; 2]> = app
        .prepared
        .cell_scene
        .quads()
        .iter()
        .filter(|quad| {
            matches!(
                app.prepared.cell_picks.get(&quad.semantic_id),
                Some(SelectionKey::Cell { x, y, .. }) if [*x, *y] == tile
            )
        })
        .flat_map(|quad| quad.positions)
        .collect();
    assert!(!points.is_empty(), "{tile:?} is drawn");
    #[allow(clippy::cast_precision_loss)]
    let count = points.len() as f32;
    let sum = points
        .iter()
        .fold([0.0, 0.0], |[a, b], [x, y]| [a + x, b + y]);
    [sum[0] / count, sum[1] / count]
}

#[test]
fn in_a_turned_view_each_strip_lies_toward_its_neighbour() {
    // ADR 0022: the raised (2, 2) has a fall strip on each of its four
    // sides; in every turned view each lies on the edge toward the plane
    // neighbour across that side, in its side's tone, as do the
    // neighbours' blocked strips toward it.
    let (_temporary, mut app) = zone_application(|root| {
        heights(root, -64, 64, |x, y| if (x, y) == (2, 2) { 8 } else { 0 });
        rule(root, 4, 4);
        wide_isometric(root);
    });
    route(&mut app, &key(Keycode::H)).unwrap();
    let step = |side: Side| match side {
        Side::MinusY => [0, -1],
        Side::PlusX => [1, 0],
        Side::PlusY => [0, 1],
        Side::MinusX => [-1, 0],
    };
    for turns in 1..4u8 {
        app.view.rotation = turns;
        app.rebuild().unwrap();
        acknowledge_ui(&mut app);
        let marks = marked(&app);
        let quads = mark_quads(&mut app);
        let mut raised = Vec::new();
        for quad in &quads {
            let Some(SelectionKey::Cell { x, y, .. }) =
                app.prepared.cell_picks.get(&quad.semantic_id)
            else {
                panic!("a strip of no cell");
            };
            let tile = [*x, *y];
            let mid = quad
                .positions
                .iter()
                .fold([0.0, 0.0], |[a, b], [x, y]| [a + x / 4.0, b + y / 4.0]);
            // The side whose neighbour's drawn centre is nearest the strip.
            let side = Side::ALL
                .into_iter()
                .min_by(|a, b| {
                    let distance = |side: Side| {
                        let [dx, dy] = step(side);
                        let [nx, ny] = drawn_centre(&app, [tile[0] + dx, tile[1] + dy]);
                        (nx - mid[0]).hypot(ny - mid[1])
                    };
                    distance(*a).total_cmp(&distance(*b))
                })
                .unwrap();
            let color = match marks[&tile][side.index()] {
                Some(Move::Fall(_)) => FALL_MARK,
                Some(Move::Blocked) => BLOCKED_MARK,
                other => panic!("turn {turns}: {tile:?} {side:?} is {other:?}"),
            };
            assert_eq!(quad.color, color, "turn {turns}: {tile:?} {side:?}");
            if tile == [2, 2] {
                raised.push(side);
            }
        }
        raised.sort_by_key(|side| side.index());
        assert_eq!(raised, Side::ALL.to_vec(), "turn {turns}");
    }
}
