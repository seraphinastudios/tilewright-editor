// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Cliff (`Action::CliffHeights`, `decisions/0017-cliff.md`): two flat
//! shelves at a recorded `top` and `bottom` on either side of the straight
//! line between two recorded points, over a ramp's cells (the corridor of
//! a radius, between the two ends), as one `terrain.set` on the `height`
//! grid. The side rule and the per-cell heights are pinned by golden tests
//! and compared with references written from the ADR's text; the drop
//! across the line is exact; the preview and the dispatch agree; replay is
//! byte for byte; undo restores every byte; the grant, the order of the
//! heights, the step refusal and the corridor's cap refuse as the ADR
//! says; a continued cliff joins exactly. The fixture is a temporary copy
//! of the neutral sample with a grant and generated heights. Dry runs run
//! everywhere; publication is checked on Linux only.
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::{fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewCatalog, PreviewLimits, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::brush::{Brush, BrushShape, segment};
use tilewright_editor_ui::cliff::{self, Cliff, Side};
use tilewright_editor_ui::corridor::{self, Axis};
use tilewright_editor_ui::sculpt::HeightChange;
use tilewright_editor_ui::{Action, Actor, RefusalCode, Session};
use tilewright_source::World;

const CHUNK: &str = "planes/main/layers/0/0_0.jsonc";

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
/// Write `height` into every cell of chunk `0_0`.
fn set_heights(root: &Path, height: impl Fn([i64; 2]) -> i32) {
    let rows: Vec<Vec<i32>> = (0..32)
        .map(|y| (0..32).map(|x| height([x, y])).collect())
        .collect();
    edit_json(root, CHUNK, |chunk| {
        chunk["terrain"]["height"] = json!({ "rows": rows });
    });
}
fn movement(root: &Path, max_step: u32) {
    edit_json(root, "profile/profile.jsonc", |profile| {
        profile["movement"] = json!({"max_step": max_step, "fall_unit": 4});
    });
}
fn view(root: &Path, bounds: [i64; 4]) {
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["view"]["bounds"] = json!(bounds);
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
        Actor::new("agent:cliff").unwrap(),
    )
}
/// The generated height of plane cell `[x, y]` of chunk `0_0`: from -6 to
/// 6.
fn generated([x, y]: [i64; 2]) -> i32 {
    i32::try_from((x * 5 + y * 3) % 13).unwrap() - 6
}
/// The sample with the range -16 to 16, the view `[0, 0, 32, 32]` (all of
/// chunk `0_0`), generated heights, no movement limits, then `configure`.
fn fixture_with(configure: impl FnOnce(&Path)) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        catalog["editing"]["heights"] = json!({"min": -16, "max": 16});
    });
    edit_json(dir.path(), "profile/profile.jsonc", |profile| {
        profile.as_object_mut().unwrap().remove("movement");
    });
    view(dir.path(), [0, 0, 32, 32]);
    set_heights(dir.path(), generated);
    configure(dir.path());
    let session = open(dir.path());
    (dir, session)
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
fn cliff_of(from: [i64; 2], to: [i64; 2], radius: u16, drop: Side, shelves: (i32, i32)) -> Cliff {
    Cliff {
        from,
        to,
        radius,
        drop,
        top: shelves.0,
        bottom: shelves.1,
    }
}
fn action(session: &Session, cliff: Cliff) -> Action {
    Action::CliffHeights {
        plane: "main".into(),
        layer: 0,
        from: cliff.from,
        to: cliff.to,
        radius: cliff.radius,
        drop: cliff.drop,
        top: cliff.top,
        bottom: cliff.bottom,
        expected: revision(session),
    }
}
fn plan(session: &Session, cliff: Cliff) -> Result<Vec<HeightChange>, RefusalCode> {
    cliff::plan(
        session.history().document().world(),
        session.catalog(),
        "main",
        0,
        &cliff,
    )
    .map_err(|error| error.code())
}
/// The sealed transaction a dry run of `action` prepares.
fn sealed(session: &mut Session, action: Action) -> String {
    session
        .dry_run(action, |prepared| prepared.change.sealed().to_owned())
        .unwrap()
}
/// The cells of the `terrain.set` on `height` a dry run of `action`
/// prepares, in order: `at`, expect, value.
fn prepared_cells(session: &mut Session, action: Action) -> Vec<HeightChange> {
    let sealed: Value = serde_json::from_str(&sealed(session, action)).unwrap();
    let operations = sealed["operations"].as_array().unwrap();
    assert_eq!(operations.len(), 1);
    assert_eq!(operations[0]["op"], "terrain.set");
    assert_eq!(operations[0]["grid"], "height");
    let number = |value: &Value| i32::try_from(value.as_i64().unwrap()).unwrap();
    operations[0]["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cell| {
            let at = [
                cell["at"][0].as_i64().unwrap(),
                cell["at"][1].as_i64().unwrap(),
            ];
            (at, number(&cell["expect"]), number(&cell["value"]))
        })
        .collect()
}
/// The committed height of plane cell `at` of chunk `0_0`.
fn height(world: &World, [x, y]: [i64; 2]) -> i32 {
    tilewright_editor_ui::heights::cell_height(&world.planes()["main"], 0, x, y).unwrap()
}

// --- References, written from the ADR's text and sharing no code with the
// engine's rules (the line is the desktop stroke's, `brush::segment`).

/// The cells: every cell within `radius` along both axes of a cell of the
/// line from `from` to `to`, inside `bounds`, with `0 ≤ (c − from)·d ≤ L²`.
fn reference_cells(
    from: [i64; 2],
    to: [i64; 2],
    radius: u16,
    bounds: [i64; 4],
) -> BTreeSet<[i64; 2]> {
    let [min_x, min_y, width, height] = bounds;
    let footprint = Brush {
        shape: BrushShape::Square,
        radius,
    };
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    segment(from, to)
        .into_iter()
        .flat_map(|centre| footprint.footprint(centre).collect::<Vec<_>>())
        .filter(|&[x, y]| x >= min_x && x < min_x + width && y >= min_y && y < min_y + height)
        .filter(|&[x, y]| {
            let dot = (x - from[0]) * dx + (y - from[1]) * dy;
            dot >= 0 && dot <= dx * dx + dy * dy
        })
        .collect()
}
/// The side of `cell`: with x to the right and y downward, the left of
/// someone at `from` facing `to` is where `dx·(y − fy) − dy·(x − fx)` is
/// negative, the right where it is positive.
fn reference_side(from: [i64; 2], to: [i64; 2], cell: [i64; 2]) -> Option<Side> {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let cross = dx * (cell[1] - from[1]) - dy * (cell[0] - from[0]);
    match cross.signum() {
        -1 => Some(Side::Left),
        1 => Some(Side::Right),
        _ => None,
    }
}
fn reference_height(cliff: Cliff, cell: [i64; 2]) -> i32 {
    if reference_side(cliff.from, cliff.to, cell) == Some(cliff.drop) {
        cliff.bottom
    } else {
        cliff.top
    }
}
/// A picture of `heights` over `width` × `rows`: a digit for each height
/// from 0 to 9, `.` for a cell not in the map.
fn picture(heights: &BTreeMap<[i64; 2], i32>, width: i64, rows: i64) -> Vec<String> {
    (0..rows)
        .map(|y| {
            (0..width)
                .map(|x| match heights.get(&[x, y]) {
                    Some(height) => char::from_digit(u32::try_from(*height).unwrap(), 10).unwrap(),
                    None => '.',
                })
                .collect()
        })
        .collect()
}

// --- Golden tests.

#[test]
fn the_side_convention_is_pinned() {
    // Facing east, the left is up the screen (smaller y) and the right is
    // down (larger y); facing south, the left is east and the right west.
    let east = Axis::new([0, 0], [4, 0]).unwrap();
    assert!(east.cross([2, -1]) < 0);
    assert!(east.cross([2, 1]) > 0);
    assert_eq!(east.cross([9, 0]), 0);
    assert!(cliff::low(east, Side::Left, [2, -1]));
    assert!(!cliff::low(east, Side::Left, [2, 1]));
    assert!(cliff::low(east, Side::Right, [2, 1]));
    assert!(!cliff::low(east, Side::Right, [2, 0]));
    assert!(!cliff::low(east, Side::Left, [2, 0]));
    let south = Axis::new([0, 0], [0, 4]).unwrap();
    assert!(cliff::low(south, Side::Left, [1, 2]));
    assert!(cliff::low(south, Side::Right, [-1, 2]));
    // The ADR's worked example: from (2, 1) to (6, 3), d = (4, 2).
    // (3, 3): 4·2 − 2·1 = 6 > 0, right. (5, 1): 4·0 − 2·3 = −6 < 0, left.
    // (4, 2): 4·1 − 2·2 = 0, on the line.
    let worked = Axis::new([2, 1], [6, 3]).unwrap();
    assert_eq!(worked.cross([3, 3]), 6);
    assert_eq!(worked.cross([5, 1]), -6);
    assert_eq!(worked.cross([4, 2]), 0);
    assert_eq!(Side::named("left"), Some(Side::Left));
    assert_eq!(Side::named("right"), Some(Side::Right));
    assert_eq!(Side::named("Left"), None);
    assert_eq!(Side::Right.name(), "right");
}

#[test]
fn the_cliff_heights_are_pinned() {
    // Flat ground at 0, the view 12 x 7; a cliff from (1, 1) to (9, 4),
    // radius 1, top 7, bottom 2. Seen from (1, 1) facing (9, 4) the right
    // is below the line on the screen. With d = (8, 3): (1, 2) lies at
    // 8·1 − 3·0 = 8, right, so bottom; (4, 2) at 8·1 − 3·3 = −1, left, so
    // top; (1, 0) lies before the start (dot −3) and is left out; the two
    // ends lie on the line and are top either way.
    let (_dir, mut session) = fixture_with(|root| {
        set_heights(root, |_| 0);
        view(root, [0, 0, 12, 7]);
    });
    let mut pictures = Vec::new();
    for drop in [Side::Right, Side::Left] {
        let cliff = cliff_of([1, 1], [9, 4], 1, drop, (7, 2));
        let changes = {
            let drawn = action(&session, cliff);
            prepared_cells(&mut session, drawn)
        };
        assert!(changes.iter().all(|&(_, before, _)| before == 0));
        let heights: BTreeMap<[i64; 2], i32> =
            changes.iter().map(|&(at, _, after)| (at, after)).collect();
        pictures.push(picture(&heights, 12, 7));
    }
    assert_eq!(
        pictures[0],
        [
            "..77........",
            ".77777......",
            ".22277777...",
            "..22222777..",
            "....222227..",
            ".......22...",
            "............",
        ]
    );
    assert_eq!(
        pictures[1],
        [
            "..22........",
            ".72222......",
            ".77722222...",
            "..77777222..",
            "....777777..",
            ".......77...",
            "............",
        ]
    );
}

#[test]
fn the_cliff_matches_the_reference_for_every_radius_and_direction() {
    let (_dir, mut session) = fixture_with(|root| view(root, [0, 0, 20, 16]));
    let world = session.history().document().world().clone();
    let bounds = [0, 0, 20, 16];
    let mut checked = 0;
    for (from, to) in [
        ([2, 2], [17, 13]),
        ([17, 13], [2, 2]),
        ([3, 12], [15, 3]),
        ([10, 1], [11, 14]),
        ([0, 7], [19, 7]),
        ([9, 15], [9, 0]),
        ([5, 5], [6, 6]),
        ([4, 9], [12, 8]),
    ] {
        for radius in 1..=8 {
            for drop in [Side::Left, Side::Right] {
                let cliff = cliff_of(from, to, radius, drop, (9, -4));
                let expected: Vec<HeightChange> = reference_cells(from, to, radius, bounds)
                    .into_iter()
                    .map(|at| (at, height(&world, at), reference_height(cliff, at)))
                    .filter(|(_, before, after)| before != after)
                    .collect();
                let found = plan(&session, cliff).unwrap();
                assert_eq!(found, expected, "{cliff:?}");
                // The preview is the plan, and the dispatch prepares it.
                assert_eq!(
                    session
                        .cliff_changes("main", 0, &cliff, revision(&session))
                        .unwrap(),
                    found
                );
                assert_eq!(
                    {
                        let drawn = action(&session, cliff);
                        prepared_cells(&mut session, drawn)
                    },
                    found
                );
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 8 * 8 * 2);
}

#[test]
fn cells_on_the_line_go_to_the_top() {
    let (_dir, session) = fixture_with(|root| set_heights(root, |_| 0));
    for drop in [Side::Left, Side::Right] {
        for (from, to) in [([0, 0], [6, 6]), ([2, 1], [14, 7]), ([20, 3], [5, 3])] {
            let cliff = cliff_of(from, to, 2, drop, (5, -5));
            let heights: BTreeMap<[i64; 2], i32> = plan(&session, cliff)
                .unwrap()
                .into_iter()
                .map(|(at, _, after)| (at, after))
                .collect();
            let axis = Axis::new(from, to).unwrap();
            let on_line: Vec<_> = heights.keys().filter(|&&at| axis.cross(at) == 0).collect();
            assert!(on_line.len() >= 4, "{cliff:?}");
            for at in on_line {
                assert_eq!(heights[at], 5, "{cliff:?} {at:?}");
            }
        }
    }
}

#[test]
fn every_edge_across_the_line_drops_exactly_and_every_other_is_level() {
    // On generated, uneven ground: after the cliff, each side edge between
    // two covered cells is exactly top − bottom when they lie on different
    // sides, and level otherwise.
    let (_dir, session) = fixture_with(|_| {});
    let world = session.history().document().world().clone();
    let mut across = 0;
    for (from, to) in [
        ([1, 1], [30, 20]),
        ([30, 2], [3, 29]),
        ([4, 16], [27, 16]),
        ([12, 30], [13, 0]),
        ([8, 8], [9, 9]),
    ] {
        for radius in 1..=8 {
            for drop in [Side::Left, Side::Right] {
                let cliff = cliff_of(from, to, radius, drop, (13, -2));
                let changed: BTreeMap<[i64; 2], i32> = plan(&session, cliff)
                    .unwrap()
                    .into_iter()
                    .map(|(at, _, after)| (at, after))
                    .collect();
                let covered = reference_cells(from, to, radius, [0, 0, 32, 32]);
                let after = |at: [i64; 2]| {
                    changed
                        .get(&at)
                        .copied()
                        .unwrap_or_else(|| height(&world, at))
                };
                let axis = Axis::new(from, to).unwrap();
                for &at in &covered {
                    for next in [[at[0] + 1, at[1]], [at[0], at[1] + 1]] {
                        if !covered.contains(&next) {
                            continue;
                        }
                        let rise = after(at).abs_diff(after(next));
                        if cliff::low(axis, drop, at) == cliff::low(axis, drop, next) {
                            assert_eq!(rise, 0, "{cliff:?} {at:?} {next:?}");
                        } else {
                            assert_eq!(rise, 15, "{cliff:?} {at:?} {next:?}");
                            across += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(across > 1000, "{across}");
}

#[test]
fn cells_outside_the_view_or_in_missing_chunks_are_left_out() {
    // The view over chunks -1_0 (no height grid: 0), 0_0 and none below.
    let (_dir, mut session) = fixture_with(|root| view(root, [-4, 28, 8, 6]));
    let cliff = cliff_of([-4, 29], [3, 31], 3, Side::Right, (7, 1));
    let changes = {
        let drawn = action(&session, cliff);
        prepared_cells(&mut session, drawn)
    };
    assert!(!changes.is_empty());
    for &([x, y], before, _) in &changes {
        assert!((-4..4).contains(&x) && (28..32).contains(&y), "({x}, {y})");
        if x < 0 {
            assert_eq!(before, 0);
        }
    }
    // A point outside the view is refused, not clipped.
    for (from, to) in [([-5, 29], [3, 31]), ([0, 29], [0, 34])] {
        let error = session
            .dry_run(
                action(&session, cliff_of(from, to, 1, Side::Left, (1, 0))),
                |_| (),
            )
            .unwrap_err();
        assert_eq!(
            error.code(),
            RefusalCode::ScopeOutsideView,
            "{from:?} {to:?}"
        );
    }
    // Only cells of missing chunks: nothing to change, and why.
    let error = session
        .dry_run(
            action(&session, cliff_of([0, 33], [3, 33], 1, Side::Left, (4, 0))),
            |_| (),
        )
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::ChangeNone);
    assert_eq!(
        error.message(),
        "cliff changes no cell: 0 covered cells already at their cliff height, 8 in map chunks that do not exist (painting terrain there creates them)"
    );
}

#[test]
fn the_same_action_prepares_the_same_bytes() {
    let (dir, mut session) = fixture_with(|_| {});
    let mut other = open(dir.path());
    let cliff = cliff_of([2, 3], [20, 9], 4, Side::Left, (12, -5));
    let first = {
        let drawn = action(&session, cliff);
        sealed(&mut session, drawn)
    };
    assert_eq!(
        {
            let drawn = action(&other, cliff);
            sealed(&mut other, drawn)
        },
        first
    );
    assert_eq!(
        {
            let drawn = action(&session, cliff);
            sealed(&mut session, drawn)
        },
        first
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_published_cliff_holds_its_heights_and_undoes_in_one_step() {
    let (dir, mut session) = fixture_with(|_| {});
    let mut records = Records::default();
    let original = fs::read(dir.path().join(CHUNK)).unwrap();
    let cliff = cliff_of([2, 3], [20, 9], 2, Side::Right, (12, -5));
    let changes = plan(&session, cliff).unwrap();
    session
        .dispatch(action(&session, cliff), &mut records)
        .unwrap();
    for &(at, _, after) in &changes {
        assert_eq!(height(session.world(), at), after, "{at:?}");
    }
    assert_eq!(height(session.world(), [31, 31]), generated([31, 31]));
    assert_eq!(session.history().depths(), (1, 0));
    let published = fs::read(dir.path().join(CHUNK)).unwrap();
    let after = revision(&session);
    session.dispatch(Action::Undo, &mut records).unwrap();
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), original);
    for &(at, before, _) in &changes {
        assert_eq!(height(session.world(), at), before, "{at:?}");
    }
    session.dispatch(Action::Redo, &mut records).unwrap();
    assert_eq!(revision(&session), after);
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), published);
    assert_eq!(records.0.len(), 3);
    // The step records the cliff as dispatched.
    let steps = session.applied_steps();
    let step = steps.last().unwrap();
    let origin = step.origin.as_ref().unwrap();
    assert!(matches!(
        origin.action(),
        Action::CliffHeights {
            radius: 2,
            drop: Side::Right,
            top: 12,
            bottom: -5,
            ..
        }
    ));
}

#[test]
fn a_continued_cliff_joins_the_previous_one_exactly() {
    // Straight on along x, and along a diagonal: the second cliff, from the
    // first one's end with the same shelves, rewrites none of the first
    // one's cells (the shared row across the joint is already at its
    // height), and the two together give every cell they cover the height
    // the one long cliff's side rule gives it, so every edge across the
    // line drops exactly and every other is level.
    for (first, second, whole) in [
        (([2, 8], [12, 8]), ([12, 8], [22, 8]), ([2, 8], [22, 8])),
        (([2, 2], [8, 5]), ([8, 5], [14, 8]), ([2, 2], [14, 8])),
        (([20, 3], [14, 12]), ([14, 12], [8, 21]), ([20, 3], [8, 21])),
    ] {
        let (_dir, mut session) = fixture_with(|_| {});
        let mut records = Records::default();
        let one = cliff_of(first.0, first.1, 2, Side::Right, (10, -3));
        let two = cliff_of(second.0, second.1, 2, Side::Right, (10, -3));
        let first_cells = reference_cells(first.0, first.1, 2, [0, 0, 32, 32]);
        let second_cells = reference_cells(second.0, second.1, 2, [0, 0, 32, 32]);
        if !cfg!(target_os = "linux") {
            // Without publication: the rule alone agrees on the shared cells.
            let a: BTreeMap<_, _> = plan(&session, one)
                .unwrap()
                .into_iter()
                .map(|(at, _, h)| (at, h))
                .collect();
            for at in first_cells.intersection(&second_cells) {
                assert_eq!(a.get(at).copied(), Some(reference_height(two, *at)));
            }
            continue;
        }
        session
            .dispatch(action(&session, one), &mut records)
            .unwrap();
        let rewritten = plan(&session, two).unwrap();
        assert!(
            rewritten.iter().all(|(at, _, _)| !first_cells.contains(at)),
            "{rewritten:?}"
        );
        session
            .dispatch(action(&session, two), &mut records)
            .unwrap();
        let long = cliff_of(whole.0, whole.1, 2, Side::Right, (10, -3));
        let union: BTreeSet<[i64; 2]> = first_cells.union(&second_cells).copied().collect();
        for &at in &union {
            assert_eq!(
                height(session.world(), at),
                reference_height(long, at),
                "{at:?}"
            );
        }
    }
}

#[test]
fn a_cliff_along_x_continued_into_the_next_window_joins_exactly() {
    // Windows do not overlap: the next window's cliff starts on the tile
    // beside the previous end, on the same line, with the same shelves. A
    // line along x crosses the vertical border at a right angle, so each
    // cliff's slab ends exactly at the border and every tile beside it is
    // covered: the join is exact. (A diagonal leaves a gap; see below.)
    if !cfg!(target_os = "linux") {
        return;
    }
    let (dir, mut session) = fixture_with(|root| view(root, [0, 0, 16, 32]));
    let mut records = Records::default();
    let west = cliff_of([0, 10], [15, 10], 1, Side::Left, (8, -8));
    session
        .dispatch(action(&session, west), &mut records)
        .unwrap();
    view(dir.path(), [16, 0, 16, 32]);
    let mut session = open(dir.path());
    let east = cliff_of([16, 10], [31, 10], 1, Side::Left, (8, -8));
    session
        .dispatch(action(&session, east), &mut records)
        .unwrap();
    for y in 9..=11 {
        let row: Vec<i32> = (12..20).map(|x| height(session.world(), [x, y])).collect();
        let expected = if y < 10 { -8 } else { 8 };
        assert_eq!(row, vec![expected; 8], "row {y}");
    }
}

#[test]
fn a_diagonal_cliff_continued_into_the_next_window_leaves_a_gap() {
    // From (0, 0) to (15, 15) in the window [0, 0, 16, 32], then from
    // (16, 16) to (31, 31) in [16, 0, 16, 32], both radius 1. Each slab
    // ends on a diagonal through its end, so (15, 16) and (16, 15), beside
    // the border, lie in neither and keep their ground heights. No cliff
    // on that line from either window can cover them; another height tool
    // must set them, as the ADR says.
    let (dir, session) = fixture_with(|root| view(root, [0, 0, 16, 32]));
    let first = cliff_of([0, 0], [15, 15], 1, Side::Right, (9, -9));
    let west: BTreeMap<[i64; 2], i32> = plan(&session, first)
        .unwrap()
        .into_iter()
        .map(|(at, _, after)| (at, after))
        .collect();
    view(dir.path(), [16, 0, 16, 32]);
    let session = open(dir.path());
    let second = cliff_of([16, 16], [31, 31], 1, Side::Right, (9, -9));
    let east: BTreeMap<[i64; 2], i32> = plan(&session, second)
        .unwrap()
        .into_iter()
        .map(|(at, _, after)| (at, after))
        .collect();
    for gap in [[15, 16], [16, 15]] {
        assert!(
            !west.contains_key(&gap) && !east.contains_key(&gap),
            "{gap:?}"
        );
        assert!(!reference_cells([0, 0], [15, 15], 1, [0, 0, 16, 32]).contains(&gap));
        assert!(!reference_cells([16, 16], [31, 31], 1, [16, 0, 16, 32]).contains(&gap));
    }
    // Their neighbours on the line are covered: the gap is just these.
    assert_eq!(west.get(&[15, 15]), Some(&9));
    assert_eq!(east.get(&[16, 16]), Some(&9));
}

#[test]
fn a_walkable_flatten_in_a_narrow_band_keeps_the_cliff_beside_it() {
    // A flatten with walkable in a band four tiles wide across a cliff: the
    // unchanged cliff cells on both sides of the band anchor the clamp, so
    // the cells at the cliff's edge are held and every edge across the line
    // keeps the full drop. This is not true of every such edit; see
    // `a_walkable_flatten_over_the_whole_cliff_grades_it_away`.
    if !cfg!(target_os = "linux") {
        return;
    }
    let (_dir, mut session) = fixture_with(|root| {
        set_heights(root, |_| 0);
        movement(root, 2);
    });
    let mut records = Records::default();
    let cliff = cliff_of([2, 10], [20, 10], 3, Side::Right, (12, 0));
    session
        .dispatch(action(&session, cliff), &mut records)
        .unwrap();
    let band: Vec<[i64; 2]> = (8..12).flat_map(|x| (7..14).map(move |y| [x, y])).collect();
    session
        .dispatch(
            Action::FlattenHeights {
                plane: "main".into(),
                layer: 0,
                cells: band,
                target: 6,
                walkable: true,
                expected: revision(&session),
            },
            &mut records,
        )
        .unwrap();
    for x in 2..=20 {
        let (above, below) = (
            height(session.world(), [x, 10]),
            height(session.world(), [x, 11]),
        );
        assert_eq!(
            above.abs_diff(below),
            12,
            "column {x}: {above} over {below}"
        );
    }
}

#[test]
fn the_grant_must_hold_both_heights_and_the_top_must_be_above_the_bottom() {
    let (_dir, mut session) = fixture_with(|_| {});
    for (shelves, code, message) in [
        (
            (17, 0),
            RefusalCode::GrantMissing,
            "cliff top 17 is outside the granted height range -16 to 16",
        ),
        (
            (0, -17),
            RefusalCode::GrantMissing,
            "cliff bottom -17 is outside the granted height range -16 to 16",
        ),
        (
            (3, 3),
            RefusalCode::InputInvalid,
            "a cliff's top must be above its bottom: top 3 is not above bottom 3",
        ),
        (
            (-2, 5),
            RefusalCode::InputInvalid,
            "a cliff's top must be above its bottom: top -2 is not above bottom 5",
        ),
    ] {
        let error = session
            .dry_run(
                action(&session, cliff_of([0, 0], [5, 0], 1, Side::Left, shelves)),
                |_| (),
            )
            .unwrap_err();
        assert_eq!((error.code(), error.message()), (code, message));
    }
    // Without the range: refused, before the view.
    let (_dir, mut session) = fixture_with(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]
                .as_object_mut()
                .unwrap()
                .remove("heights");
        });
    });
    let error = session
        .dry_run(
            action(&session, cliff_of([0, 0], [500, 0], 1, Side::Left, (1, 0))),
            |_| (),
        )
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::GrantMissing);
}

#[test]
fn a_drop_within_max_step_is_refused_as_a_step_only_with_movement() {
    let (_dir, mut session) = fixture_with(|root| movement(root, 4));
    for (shelves, refused) in [
        ((4, 0), true),
        ((1, -3), true),
        ((3, 2), true),
        ((5, 0), false),
    ] {
        let cliff = cliff_of([0, 0], [6, 0], 1, Side::Right, shelves);
        let result = session.dry_run(action(&session, cliff), |_| ());
        if refused {
            let error = result.unwrap_err();
            assert_eq!(error.code(), RefusalCode::TargetUnsupported, "{shelves:?}");
            assert!(
                error.message().ends_with("that is a step; use Flatten"),
                "{error}"
            );
        } else {
            assert!(result.is_ok(), "{shelves:?}");
        }
    }
    let error = session
        .dry_run(
            action(&session, cliff_of([0, 0], [6, 0], 1, Side::Right, (4, 0))),
            |_| (),
        )
        .unwrap_err();
    assert_eq!(
        error.message(),
        "a cliff drop of 4 (top 4, bottom 0) is at most the profile's movement.max_step 4, so it can be walked: that is a step; use Flatten"
    );
    // Checked after the range and before the view.
    assert_eq!(
        plan(&session, cliff_of([0, 0], [100, 0], 1, Side::Left, (2, 0))),
        Err(RefusalCode::TargetUnsupported)
    );
    assert_eq!(
        plan(&session, cliff_of([0, 0], [6, 0], 1, Side::Left, (20, 0))),
        Err(RefusalCode::GrantMissing)
    );
    // Without movement limits, any drop is a cliff.
    let (_dir, session) = fixture_with(|_| {});
    assert!(plan(&session, cliff_of([0, 0], [6, 0], 1, Side::Right, (1, 0))).is_ok());
}

#[test]
fn the_corridor_cap_refuses_rather_than_truncating() {
    // A view of 256 x 64 tiles, loaded with a cell budget that allows it:
    // radius 8 along row 24 covers 256 x 17 = 4,352 cells and is refused
    // whole; radius 7 covers 3,840 and is kept whole.
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        catalog["editing"]["heights"] = json!({"min": -16, "max": 16});
    });
    edit_json(dir.path(), "profile/profile.jsonc", |profile| {
        profile.as_object_mut().unwrap().remove("movement");
    });
    view(dir.path(), [0, 0, 256, 64]);
    let document = WorldDocument::open(dir.path()).unwrap();
    let limits = PreviewLimits {
        maximum_cells: 256 * 64,
        ..PreviewLimits::default()
    };
    let (catalog, _): (PreviewCatalog, _) =
        loader::load(document.source(), document.world(), limits).unwrap();
    let world = document.world();
    let plan = |radius: u16| {
        cliff::plan(
            world,
            &catalog,
            "main",
            0,
            &cliff_of([0, 24], [255, 24], radius, Side::Left, (16, 0)),
        )
    };
    let error = plan(8).unwrap_err();
    assert_eq!(error.code(), RefusalCode::InputBudget);
    assert_eq!(
        error.message(),
        "the corridor covers more than 4096 cells; it is refused whole, never cut short: use a smaller radius or a shorter line"
    );
    assert_eq!(
        corridor::corridor(&[[0, 24], [255, 24]], 7, [0, 0, 256, 64])
            .unwrap()
            .len(),
        3840
    );
    // Only chunk 0_0 exists in the view: radius 7 changes cells there only.
    let changes = plan(7).unwrap();
    assert!(!changes.is_empty());
    for &(at, _, after) in &changes {
        assert!(at[0] < 32 && (17..32).contains(&at[1]), "{at:?}");
        assert_eq!(after, if at[1] < 24 { 0 } else { 16 }, "{at:?}");
    }
}

#[test]
fn refusals_carry_their_codes_and_messages_and_leave_nothing_prepared() {
    let (_dir, mut session) = fixture_with(|_| {});
    let mut records = Records::default();
    let cases = [
        (
            cliff_of([3, 3], [3, 3], 0, Side::Left, (1, 0)),
            RefusalCode::InputInvalid,
            "a cliff needs two different points",
        ),
        (
            cliff_of([0, 0], [4, 0], 9, Side::Left, (1, 0)),
            RefusalCode::InputBudget,
            "a corridor radius is at most 8",
        ),
        (
            cliff_of([0, 0], [4, 0], 0, Side::Left, (1, 0)),
            RefusalCode::InputInvalid,
            "a cliff needs a radius of at least 1 so both shelves are drawn",
        ),
        // The radius before the heights.
        (
            cliff_of([0, 0], [4, 0], 0, Side::Left, (1025, 0)),
            RefusalCode::InputInvalid,
            "a cliff needs a radius of at least 1 so both shelves are drawn",
        ),
        (
            cliff_of([0, 0], [4, 0], 1, Side::Left, (1025, 0)),
            RefusalCode::InputBudget,
            "a cliff top or bottom is a height from -1024 to 1024",
        ),
        (
            cliff_of([0, 0], [4, 0], 1, Side::Left, (0, i32::MIN)),
            RefusalCode::InputBudget,
            "a cliff top or bottom is a height from -1024 to 1024",
        ),
        (
            cliff_of([0, 0], [4097, 0], 0, Side::Left, (1, 0)),
            RefusalCode::InputBudget,
            "the line from (0, 0) to (4097, 0) is longer than 4096 cells",
        ),
        (
            cliff_of([0, 0], [32, 0], 1, Side::Left, (1, 0)),
            RefusalCode::ScopeOutsideView,
            "height editing is limited to the active view",
        ),
    ];
    for (cliff, code, message) in cases {
        let error = session
            .dispatch(action(&session, cliff), &mut records)
            .unwrap_err();
        assert_eq!(
            (error.code(), error.message()),
            (code, message),
            "{cliff:?}"
        );
        assert!(session.history().pending().is_none());
    }
    // A stale revision, through the dispatch and the preview.
    let mut stale = action(&session, cliff_of([0, 0], [4, 0], 1, Side::Left, (1, 0)));
    if let Action::CliffHeights { expected, .. } = &mut stale {
        *expected = [9; 32];
    }
    assert_eq!(
        session.dispatch(stale, &mut records).unwrap_err().code(),
        RefusalCode::RevisionStale
    );
    assert_eq!(
        session
            .cliff_changes(
                "main",
                0,
                &cliff_of([0, 0], [4, 0], 1, Side::Left, (1, 0)),
                [9; 32]
            )
            .unwrap_err()
            .code(),
        RefusalCode::RevisionStale
    );
    // Every cell already at its height: nothing to change, and why.
    let (_dir, mut shelved) =
        fixture_with(|root| set_heights(root, |[_, y]| if y > 3 { -1 } else { 4 }));
    let error = shelved
        .dry_run(
            action(&shelved, cliff_of([0, 3], [6, 3], 1, Side::Right, (4, -1))),
            |_| (),
        )
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::ChangeNone);
    assert_eq!(
        error.message(),
        "cliff changes no cell: 21 covered cells already at their cliff height, 0 in map chunks that do not exist (painting terrain there creates them)"
    );
    assert!(records.0.is_empty());
}

#[test]
fn at_a_turn_the_second_cliff_takes_the_corner() {
    // East from (2, 10) to (12, 10), then south to (12, 20), both radius 2,
    // dropping right (south of the first line, west of the second). The
    // tiles both cover take the second cliff's side: (10, 10) and (11, 10)
    // lie on the first line (top) but west of the second (bottom), so the
    // edge jogs one row for the radius's width at the corner, as the ADR
    // records. Every edge across the second line still drops exactly.
    if !cfg!(target_os = "linux") {
        return;
    }
    let (_dir, mut session) = fixture_with(|root| set_heights(root, |_| 0));
    let mut records = Records::default();
    let east = cliff_of([2, 10], [12, 10], 2, Side::Right, (9, 1));
    let south = cliff_of([12, 10], [12, 20], 2, Side::Right, (9, 1));
    session
        .dispatch(action(&session, east), &mut records)
        .unwrap();
    session
        .dispatch(action(&session, south), &mut records)
        .unwrap();
    let at = |x, y| height(session.world(), [x, y]);
    assert_eq!(
        (at(9, 10), at(10, 10), at(11, 10), at(12, 10)),
        (9, 1, 1, 9)
    );
    assert_eq!((at(10, 9), at(11, 9)), (9, 9));
    for y in 10..=20 {
        assert_eq!((at(11, y), at(12, y)), (1, 9), "row {y}");
    }
}

#[test]
fn radius_zero_is_refused_because_it_draws_no_shelf() {
    // With radius 0 there are no shelves, only the line's own cells. Along
    // an axis or at 45° every one lies on the line, so all would become
    // top: a ridge, not a cliff. On other lines they form a one-cell
    // staircase that drops across the line only at scattered side edges.
    // Refused, through the dispatch and the preview alike, before the
    // grant, the step and the view are read.
    let (_dir, mut session) = fixture_with(|root| movement(root, 99));
    for (from, to) in [
        ([0, 5], [9, 5]),
        ([2, 2], [9, 9]),
        ([1, 1], [9, 4]),
        ([0, 0], [0, 500]),
    ] {
        for drop in [Side::Left, Side::Right] {
            let cliff = cliff_of(from, to, 0, drop, (40, 0));
            let error = session
                .dry_run(action(&session, cliff), |_| ())
                .unwrap_err();
            assert_eq!(
                (error.code(), error.message()),
                (
                    RefusalCode::InputInvalid,
                    "a cliff needs a radius of at least 1 so both shelves are drawn"
                ),
                "{cliff:?}"
            );
            let preview = session
                .cliff_changes("main", 0, &cliff, revision(&session))
                .unwrap_err();
            assert_eq!(preview.message(), error.message());
        }
    }
    // Radius 1 on the same lines draws both shelves.
    let (_dir, session) = fixture_with(|root| set_heights(root, |_| 0));
    for (from, to) in [([0, 5], [9, 5]), ([2, 2], [9, 9]), ([1, 1], [9, 4])] {
        let changes = plan(&session, cliff_of(from, to, 1, Side::Right, (6, -6))).unwrap();
        assert!(changes.iter().any(|&(_, _, after)| after == 6), "{from:?}");
        assert!(changes.iter().any(|&(_, _, after)| after == -6), "{from:?}");
    }
}

#[test]
fn a_walkable_flatten_over_the_whole_cliff_grades_it_away() {
    // The limit of the claim above (ADR 0017, "After a cliff"): the ADR
    // 0012 clamp holds a cliff's edge only when unchanged tiles beside the
    // edit anchor it or holding is the only way to meet the bounds. A
    // flatten to 6 with walkable over every column of a cliff from 0 to 12
    // under max_step 2 has no unchanged cliff cells beside it, and grades
    // every edge across the line to level.
    if !cfg!(target_os = "linux") {
        return;
    }
    let (_dir, mut session) = fixture_with(|root| {
        set_heights(root, |_| 0);
        movement(root, 2);
    });
    let mut records = Records::default();
    let cliff = cliff_of([0, 10], [31, 10], 3, Side::Right, (12, 0));
    session
        .dispatch(action(&session, cliff), &mut records)
        .unwrap();
    let band: Vec<[i64; 2]> = (0..32).flat_map(|x| (7..15).map(move |y| [x, y])).collect();
    session
        .dispatch(
            Action::FlattenHeights {
                plane: "main".into(),
                layer: 0,
                cells: band,
                target: 6,
                walkable: true,
                expected: revision(&session),
            },
            &mut records,
        )
        .unwrap();
    for x in 0..32 {
        let (above, below) = (
            height(session.world(), [x, 10]),
            height(session.world(), [x, 11]),
        );
        assert_eq!(above, below, "column {x}: {above} over {below}");
    }
}
