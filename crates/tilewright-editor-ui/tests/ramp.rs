// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Ramp (`Action::RampHeights`, `decisions/0015-ramp.md`): an even slope
//! between two recorded points and two recorded heights, over the corridor
//! of a radius around the line between them, as one `terrain.set` on the
//! `height` grid. The corridor, the axis and the per-cell heights are
//! pinned by golden tests and compared with references written from the
//! ADR's text; the preview and the dispatch agree; replay is byte for
//! byte; undo restores every byte; the grant, the slope check and the
//! corridor's cap refuse as the ADR says. The fixture is a temporary copy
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
use tilewright_editor_ui::corridor::{self, Axis};
use tilewright_editor_ui::ramp::{self, Ramp};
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
        Actor::new("agent:ramp").unwrap(),
    )
}
/// The generated height of plane cell `[x, y]` of chunk `0_0`: from -6 to
/// 6.
fn generated([x, y]: [i64; 2]) -> i32 {
    i32::try_from((x * 5 + y * 3) % 13).unwrap() - 6
}
/// The sample with the range -16 to 16, the view `[0, 0, 32, 32]` (all of
/// chunk `0_0`), generated heights, then `configure`.
fn fixture_with(configure: impl FnOnce(&Path)) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        catalog["editing"]["heights"] = json!({"min": -16, "max": 16});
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
fn ramp_of(from: [i64; 2], to: [i64; 2], radius: u16, heights: (i32, i32)) -> Ramp {
    Ramp {
        from,
        to,
        radius,
        from_height: heights.0,
        to_height: heights.1,
    }
}
fn action(session: &Session, ramp: Ramp, check_walkable: bool) -> Action {
    Action::RampHeights {
        plane: "main".into(),
        layer: 0,
        from: ramp.from,
        to: ramp.to,
        radius: ramp.radius,
        from_height: ramp.from_height,
        to_height: ramp.to_height,
        check_walkable,
        expected: revision(session),
    }
}
fn plan(
    session: &Session,
    ramp: Ramp,
    check_walkable: bool,
) -> Result<Vec<HeightChange>, RefusalCode> {
    ramp::plan(
        session.history().document().world(),
        session.catalog(),
        "main",
        0,
        &ramp,
        check_walkable,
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

/// The corridor: every cell within `radius` along both axes of a cell of
/// the line from `from` to `to`, inside `bounds`.
fn reference_corridor(
    from: [i64; 2],
    to: [i64; 2],
    radius: i64,
    bounds: [i64; 4],
) -> BTreeSet<[i64; 2]> {
    let [min_x, min_y, width, height] = bounds;
    let footprint = Brush {
        shape: BrushShape::Square,
        radius: u16::try_from(radius).unwrap(),
    };
    segment(from, to)
        .into_iter()
        .flat_map(|centre| footprint.footprint(centre).collect::<Vec<_>>())
        .filter(|&[x, y]| x >= min_x && x < min_x + width && y >= min_y && y < min_y + height)
        .collect()
}
/// Whether `cell` lies between the ends: `0 ≤ dot(cell − from, to − from)
/// ≤ L²`.
fn reference_between(from: [i64; 2], to: [i64; 2], cell: [i64; 2]) -> bool {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let dot = (cell[0] - from[0]) * dx + (cell[1] - from[1]) * dy;
    dot >= 0 && dot <= dx * dx + dy * dy
}
/// The height at `cell`: the exact `from_height + Δh·s/L²`, `s` the dot
/// product clamped to `[0, L²]`, rounded to the nearest integer with an
/// exact half upward.
fn reference_height(from: [i64; 2], to: [i64; 2], cell: [i64; 2], heights: (i32, i32)) -> i32 {
    let (dx, dy) = (i128::from(to[0] - from[0]), i128::from(to[1] - from[1]));
    let length = dx * dx + dy * dy;
    let dot = i128::from(cell[0] - from[0]) * dx + i128::from(cell[1] - from[1]) * dy;
    let s = dot.max(0).min(length);
    let numerator = i128::from(heights.1 - heights.0) * s;
    let whole = numerator.div_euclid(length);
    let remainder = numerator - whole * length;
    let rounded = if 2 * remainder >= length {
        whole + 1
    } else {
        whole
    };
    i32::try_from(i128::from(heights.0) + rounded).unwrap()
}

// --- Golden tests.

#[test]
fn the_line_and_the_corridor_are_pinned() {
    assert_eq!(
        corridor::line([0, 0], [5, 2]).unwrap(),
        [[0, 0], [1, 0], [2, 1], [3, 1], [4, 2], [5, 2]]
    );
    assert_eq!(
        corridor::line([3, 4], [0, 0]).unwrap(),
        [[3, 4], [2, 3], [1, 2], [1, 1], [0, 0]]
    );
    // Radius 1 around (1, 1) to (4, 2), clipped to x < 5.
    let picture = |cells: &[[i64; 2]]| -> String {
        (0..5)
            .map(|y| {
                (0..7)
                    .map(|x| if cells.contains(&[x, y]) { '#' } else { '.' })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let cells = corridor::corridor(&[[1, 1], [4, 2]], 1, [0, 0, 5, 7]).unwrap();
    assert_eq!(
        picture(&cells),
        "####...\n#####..\n#####..\n..###..\n.......",
    );
    assert!(cells.windows(2).all(|pair| pair[0] < pair[1]));
    let cells = corridor::corridor(&[[1, 1], [4, 2]], 0, [0, 0, 7, 7]).unwrap();
    assert_eq!(
        picture(&cells),
        ".......\n.##....\n...##..\n.......\n......."
    );
}

#[test]
fn the_corridor_and_the_axis_match_the_references() {
    let bounds = [-3, -2, 12, 9];
    let mut checked = 0;
    for from in [[0, 0], [2, 3], [-3, 6], [8, 0]] {
        for to in [[5, 1], [0, 0], [-1, -2], [8, 6], [2, 4]] {
            for radius in 0..=3 {
                let expected = reference_corridor(from, to, radius, bounds);
                let found = corridor::corridor(&[from, to], u16::try_from(radius).unwrap(), bounds)
                    .unwrap();
                assert_eq!(
                    found,
                    expected.into_iter().collect::<Vec<_>>(),
                    "{from:?} {to:?} {radius}"
                );
                if from == to {
                    continue;
                }
                let axis = Axis::new(from, to).unwrap();
                for &cell in &found {
                    for heights in [(0, 9), (5, -7), (-16, 16), (3, 3), (0, 1)] {
                        assert_eq!(
                            axis.height(cell, heights.0, heights.1),
                            reference_height(from, to, cell, heights),
                            "{from:?} {to:?} {cell:?} {heights:?}"
                        );
                    }
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, (4 * 5 - 1) * 4);
}

#[test]
fn the_ramp_heights_are_pinned() {
    // Flat ground at 0, the view 12 x 6; a ramp from (1, 2) at 0 to (8, 3)
    // at 6, radius 1. The corridor's squares reach past both ends; those
    // cells are left out. Every cell takes its place along the axis: at
    // (5, 1), dot((4, -1), (7, 1)) = 27 of L² = 50, so 6 · 27 / 50 = 3.24
    // → 3; at (8, 3), 50 of 50 → 6. Cells that stay at 0 are not shown.
    let (_dir, mut session) = fixture_with(|root| {
        set_heights(root, |_| 0);
        view(root, [0, 0, 12, 6]);
    });
    let ramp = ramp_of([1, 2], [8, 3], 1, (0, 6));
    let changes = {
        let ramped = action(&session, ramp, false);
        prepared_cells(&mut session, ramped)
    };
    let heights: BTreeMap<[i64; 2], i32> =
        changes.iter().map(|&(at, _, after)| (at, after)).collect();
    let picture: Vec<String> = (0..6)
        .map(|y| {
            (0..12)
                .map(|x| match heights.get(&[x, y]) {
                    Some(height) => char::from_digit(u32::try_from(*height).unwrap(), 10).unwrap(),
                    None => '.',
                })
                .collect()
        })
        .collect();
    assert_eq!(
        picture,
        [
            "............",
            "..1223......",
            "..1233456...",
            "..1233456...",
            "....3445....",
            "............",
        ]
    );
    // Cells left out: those already at 0 (the landing at the start).
    assert!(
        changes
            .iter()
            .all(|&(_, before, after)| before == 0 && after != 0)
    );
}

#[test]
fn the_ramp_matches_the_reference_on_any_ground() {
    let (_dir, mut session) = fixture_with(|root| view(root, [0, 0, 16, 12]));
    let world = session.history().document().world().clone();
    let mut checked = 0;
    for (from, to) in [
        ([0, 0], [15, 11]),
        ([3, 9], [12, 2]),
        ([7, 5], [7, 6]),
        ([15, 0], [0, 0]),
    ] {
        for radius in [0, 2, 8] {
            for heights in [(0, 9), (-16, 16), (4, -3), (2, 2)] {
                let ramp = ramp_of(from, to, radius, heights);
                let expected: Vec<HeightChange> =
                    reference_corridor(from, to, i64::from(radius), [0, 0, 16, 12])
                        .into_iter()
                        .filter(|&at| reference_between(from, to, at))
                        .map(|at| {
                            (
                                at,
                                height(&world, at),
                                reference_height(from, to, at, heights),
                            )
                        })
                        .filter(|(_, before, after)| before != after)
                        .collect();
                let found = plan(&session, ramp, false).unwrap();
                assert_eq!(found, expected, "{ramp:?}");
                // The preview is the plan, and the dispatch prepares it.
                assert_eq!(
                    session
                        .ramp_changes("main", 0, &ramp, false, revision(&session))
                        .unwrap(),
                    found
                );
                assert_eq!(
                    {
                        let ramped = action(&session, ramp, false);
                        prepared_cells(&mut session, ramped)
                    },
                    found
                );
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 4 * 3 * 4);
}

#[test]
fn cells_outside_the_view_or_in_missing_chunks_are_left_out() {
    // The view over chunks -1_0 (no height grid: 0), 0_0 and none below.
    let (_dir, mut session) = fixture_with(|root| view(root, [-4, 28, 8, 6]));
    let ramp = ramp_of([-4, 29], [3, 31], 3, (0, 7));
    let changes = {
        let ramped = action(&session, ramp, false);
        prepared_cells(&mut session, ramped)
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
                action(&session, ramp_of(from, to, 0, (0, 1)), false),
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
            action(&session, ramp_of([0, 32], [3, 33], 0, (0, 4)), false),
            |_| (),
        )
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::ChangeNone);
    assert_eq!(
        error.message(),
        "ramp changes no cell: 0 covered cells already at their ramp height, 4 in map chunks that do not exist (painting terrain there creates them)"
    );
}

#[test]
fn the_same_action_prepares_the_same_bytes() {
    let (dir, mut session) = fixture_with(|_| {});
    let mut other = open(dir.path());
    let ramp = ramp_of([2, 3], [20, 9], 4, (-5, 12));
    let first = {
        let ramped = action(&session, ramp, false);
        sealed(&mut session, ramped)
    };
    assert_eq!(
        {
            let ramped = action(&other, ramp, false);
            sealed(&mut other, ramped)
        },
        first
    );
    assert_eq!(
        {
            let ramped = action(&session, ramp, false);
            sealed(&mut session, ramped)
        },
        first
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_published_ramp_holds_its_heights_and_undoes_in_one_step() {
    let (dir, mut session) = fixture_with(|_| {});
    let mut records = Records::default();
    let original = fs::read(dir.path().join(CHUNK)).unwrap();
    let ramp = ramp_of([2, 3], [20, 9], 2, (-5, 12));
    let changes = plan(&session, ramp, false).unwrap();
    session
        .dispatch(action(&session, ramp, false), &mut records)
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
    // The step records the ramp as dispatched.
    let steps = session.applied_steps();
    let step = steps.last().unwrap();
    let origin = step.origin.as_ref().unwrap();
    assert!(matches!(
        origin.action(),
        Action::RampHeights { radius: 2, .. }
    ));
}

#[test]
fn a_continued_ramp_joins_the_previous_one_without_a_step() {
    // On flat ground, (2, 4) at 0 to (12, 4) at 10, radius 2; then on from
    // its end, with the height read there, to (22, 4) at 0. The second
    // ramp leaves out the corridor cells behind its start, so it never
    // rewrites the first ramp's end: along the whole path, and on every row
    // across it, each step is the slope's.
    let (_dir, mut session) = fixture_with(|root| set_heights(root, |_| 0));
    let mut records = Records::default();
    let first = ramp_of([2, 4], [12, 4], 2, (0, 10));
    let planned = plan(&session, first, false).unwrap();
    // No cell before the start or past the end.
    assert!(planned.iter().all(|&([x, _], _, _)| (2..=12).contains(&x)));
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    session
        .dispatch(action(&session, first, false), &mut records)
        .unwrap();
    let joined = height(session.world(), [12, 4]);
    assert_eq!(joined, 10);
    let second = ramp_of([12, 4], [22, 4], 2, (joined, 0));
    session
        .dispatch(action(&session, second, false), &mut records)
        .unwrap();
    for y in 2..=6 {
        let row: Vec<i32> = (2..=22).map(|x| height(session.world(), [x, y])).collect();
        let expected: Vec<i32> = (0..=10).chain((0..10).rev()).collect();
        assert_eq!(row, expected, "row {y}");
    }
}

#[test]
fn the_grant_must_hold_both_end_heights() {
    let (_dir, mut session) = fixture_with(|_| {});
    for (heights, message) in [
        (
            (17, 0),
            "ramp from_height 17 is outside the granted height range -16 to 16",
        ),
        (
            (0, -17),
            "ramp to_height -17 is outside the granted height range -16 to 16",
        ),
    ] {
        let error = session
            .dry_run(
                action(&session, ramp_of([0, 0], [5, 0], 0, heights), false),
                |_| (),
            )
            .unwrap_err();
        assert_eq!(error.code(), RefusalCode::GrantMissing);
        assert_eq!(error.message(), message);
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
            action(&session, ramp_of([0, 0], [500, 0], 0, (0, 1)), false),
            |_| (),
        )
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::GrantMissing);
}

#[test]
fn the_slope_check_passes_a_walkable_ramp_and_refuses_a_steep_one() {
    let (_dir, mut session) = fixture_with(|root| {
        set_heights(root, |[x, _]| if x < 16 { 0 } else { 12 });
        movement(root, 2);
    });
    // 0 to 12 over 6 steps along x: each step 2. Passes, and the result is
    // the rule's, unchanged: there is no clamp.
    let gentle = ramp_of([10, 5], [16, 5], 2, (0, 12));
    let checked = plan(&session, gentle, true).unwrap();
    assert_eq!(checked, plan(&session, gentle, false).unwrap());
    // The side walls are exempt: the ramp's cells on rows 3 and 7 differ
    // from the ground at 0 beside them (rows 2 and 8) by up to 10.
    assert!(
        checked
            .iter()
            .any(|&([x, y], _, after)| x == 15 && y == 3 && after == 10)
    );
    // 0 to 12 over 4 steps: steps of 3. Refused, naming the steepest edge.
    let steep = ramp_of([12, 5], [16, 5], 2, (0, 12));
    // 25 cells between the ends; the 5 at x = 12 stay 0 and the 5 at
    // x = 16 stay 12.
    assert_eq!(plan(&session, steep, false).unwrap().len(), 15);
    let error = session
        .dry_run(action(&session, steep, true), |_| ())
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::TargetUnsupported);
    assert_eq!(
        error.message(),
        "ramp too steep to walk: the side edge from (12, 3) at height 0 to (13, 3) at height 3 rises 3, more than the profile's movement.max_step 2; the ramp rises 12 between ends 4 tiles apart along x or y; with its ends at least 6 tiles apart along x or y it would pass"
    );
    // The preview says the same.
    let preview = session
        .ramp_changes("main", 0, &steep, true, revision(&session))
        .unwrap_err();
    assert_eq!(preview.message(), error.message());
    // A diagonal ramp is gentler per side edge: 12 over 5 steps each way
    // passes with radius 1, where 12 over 5 steps along x does not.
    let diagonal = ramp_of([10, 5], [15, 10], 1, (0, 12));
    let passed = plan(&session, diagonal, true).unwrap();
    assert!(passed.len() > 10);
    let straight = ramp_of([10, 5], [15, 5], 1, (0, 12));
    assert_eq!(
        plan(&session, straight, true),
        Err(RefusalCode::TargetUnsupported)
    );
}

#[test]
fn a_max_step_of_zero_allows_no_rise() {
    let (_dir, mut session) = fixture_with(|root| {
        set_heights(root, |_| 0);
        movement(root, 0);
    });
    let error = session
        .dry_run(
            action(&session, ramp_of([0, 0], [20, 0], 0, (0, 1)), true),
            |_| (),
        )
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::TargetUnsupported);
    assert!(
        error.message().ends_with(
            "a max_step of 0 allows no rise at all, so no ramp between two different heights passes"
        ),
        "{error}"
    );
    // A level ramp passes any max_step.
    assert!(plan(&session, ramp_of([0, 0], [20, 0], 0, (3, 3)), true).is_ok());
}

#[test]
fn the_slope_check_is_refused_without_movement_limits() {
    let (_dir, mut session) = fixture_with(|_| {});
    let error = session
        .dry_run(
            action(&session, ramp_of([0, 0], [5, 0], 0, (0, 1)), true),
            |_| (),
        )
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::TargetUnsupported);
    assert_eq!(
        error.message(),
        "the walkable check refused: the World profile has no movement limits (profile movement.max_step), so there is no step to check; ramp without check_walkable"
    );
    // Checked after the range and before the view.
    let error = session
        .dry_run(
            action(&session, ramp_of([0, 0], [100, 0], 0, (0, 1)), true),
            |_| (),
        )
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::TargetUnsupported);
    let error = session
        .dry_run(
            action(&session, ramp_of([0, 0], [5, 0], 0, (0, 99)), true),
            |_| (),
        )
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::GrantMissing);
}

#[test]
fn the_corridor_cap_refuses_rather_than_truncating() {
    // A catalog whose view holds 256 x 64 tiles, loaded with a cell budget
    // that allows it: the corridor of radius 8 along the 256 tiles of row
    // 24 covers 256 x 17 = 4,352 cells and is refused whole, not cut short;
    // radius 7 covers 256 x 15 = 3,840 and is kept whole.
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        catalog["editing"]["heights"] = json!({"min": -16, "max": 16});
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
        ramp::plan(
            world,
            &catalog,
            "main",
            0,
            &ramp_of([0, 24], [255, 24], radius, (0, 16)),
            false,
        )
    };
    let error = plan(8).unwrap_err();
    assert_eq!(error.code(), RefusalCode::InputBudget);
    assert_eq!(
        error.message(),
        "the corridor covers more than 4096 cells; it is refused whole, never cut short: use a smaller radius or a shorter line"
    );
    let cells = corridor::corridor(&[[0, 24], [255, 24]], 7, [0, 0, 256, 64]).unwrap();
    assert_eq!(cells.len(), 3840);
    // Only chunk 0_0 (x and y from 0 to 31) exists in the view: radius 7
    // changes cells there only, each to its place along the axis.
    let changes = plan(7).unwrap();
    assert!(!changes.is_empty());
    let axis = Axis::new([0, 24], [255, 24]).unwrap();
    for &(at, before, after) in &changes {
        assert!(at[0] < 32 && (17..32).contains(&at[1]), "{at:?}");
        assert_eq!((before, after), (0, axis.height(at, 0, 16)));
    }
}

#[test]
fn refusals_carry_their_codes_and_messages_and_leave_nothing_prepared() {
    let (_dir, mut session) = fixture_with(|_| {});
    let mut records = Records::default();
    let cases = [
        (
            ramp_of([3, 3], [3, 3], 0, (0, 1)),
            RefusalCode::InputInvalid,
            "a ramp needs two different points",
        ),
        (
            ramp_of([0, 0], [4, 0], 9, (0, 1)),
            RefusalCode::InputBudget,
            "a corridor radius is at most 8",
        ),
        (
            ramp_of([0, 0], [4, 0], 0, (1025, 1)),
            RefusalCode::InputBudget,
            "a ramp end height is a height from -1024 to 1024",
        ),
        (
            ramp_of([0, 0], [4, 0], 0, (0, i32::MIN)),
            RefusalCode::InputBudget,
            "a ramp end height is a height from -1024 to 1024",
        ),
        (
            ramp_of([0, 0], [4097, 0], 0, (0, 1)),
            RefusalCode::InputBudget,
            "the line from (0, 0) to (4097, 0) is longer than 4096 cells",
        ),
        (
            ramp_of([0, 0], [32, 0], 0, (0, 1)),
            RefusalCode::ScopeOutsideView,
            "height editing is limited to the active view",
        ),
    ];
    for (ramp, code, message) in cases {
        let error = session
            .dispatch(action(&session, ramp, false), &mut records)
            .unwrap_err();
        assert_eq!((error.code(), error.message()), (code, message), "{ramp:?}");
        assert!(session.history().pending().is_none());
    }
    // A stale revision.
    let mut stale = action(&session, ramp_of([0, 0], [4, 0], 0, (0, 1)), false);
    if let Action::RampHeights { expected, .. } = &mut stale {
        *expected = [9; 32];
    }
    assert_eq!(
        session.dispatch(stale, &mut records).unwrap_err().code(),
        RefusalCode::RevisionStale
    );
    assert_eq!(
        session
            .ramp_changes(
                "main",
                0,
                &ramp_of([0, 0], [4, 0], 0, (0, 1)),
                false,
                [9; 32]
            )
            .unwrap_err()
            .code(),
        RefusalCode::RevisionStale
    );
    // Every cell already at its height: nothing to change, and why.
    let (_dir, mut level) = fixture_with(|root| set_heights(root, |_| 4));
    let error = level
        .dry_run(
            action(&level, ramp_of([0, 0], [6, 0], 1, (4, 4)), false),
            |_| (),
        )
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::ChangeNone);
    assert_eq!(
        error.message(),
        "ramp changes no cell: 14 covered cells already at their ramp height, 0 in map chunks that do not exist (painting terrain there creates them)"
    );
    assert!(records.0.is_empty());
}

#[test]
fn the_check_refuses_a_ramp_whose_tiles_are_not_all_side_joined() {
    let (_dir, mut session) = fixture_with(|root| {
        set_heights(root, |_| 0);
        movement(root, 1);
    });
    // Radius 0 off an axis: some hops are diagonal, with no side edge to
    // check, so the check could pass any steepness. It is refused, in both
    // directions, also where other hops share a side ((0, 0) to (3, 1)).
    for ramp in [
        ramp_of([0, 0], [10, 10], 0, (0, 16)),
        ramp_of([10, 10], [0, 0], 0, (16, 0)),
        ramp_of([0, 0], [2, 4], 0, (0, 7)),
        ramp_of([2, 4], [0, 0], 0, (7, 0)),
        ramp_of([3, 3], [4, 4], 0, (0, 1)),
        ramp_of([0, 0], [3, 1], 0, (0, 9)),
    ] {
        let error = session
            .dry_run(action(&session, ramp, true), |_| ())
            .unwrap_err();
        assert_eq!(error.code(), RefusalCode::TargetUnsupported, "{ramp:?}");
        assert_eq!(
            error.message(),
            "the walkable check refused: with radius 0 the ramp's tiles are not all joined through side neighbours, so a side step cannot cross every hop and its slope cannot be checked; use a radius of at least 1",
        );
        // Without the check, the rule alone draws it.
        assert!(plan(&session, ramp, false).is_ok(), "{ramp:?}");
    }
    // Radius 0 along an axis is one row or column: checked as usual.
    assert!(plan(&session, ramp_of([0, 3], [10, 3], 0, (0, 10)), true).is_ok());
    assert_eq!(
        plan(&session, ramp_of([4, 0], [4, 5], 0, (0, 10)), true),
        Err(RefusalCode::TargetUnsupported)
    );
    // Radius 1 on the same diagonal is checked: each side edge rises 0.8
    // before rounding, so at most 1, and it passes under max_step 1.
    assert!(plan(&session, ramp_of([0, 0], [10, 10], 1, (0, 16)), true).is_ok());
}

#[test]
fn every_ramp_with_a_radius_of_one_or_more_is_four_connected() {
    // Every pair of different ends in a 7 x 7 square, every radius from 1
    // to 8, unclipped and clipped to that square: the tiles between the
    // ends are 4-connected. With radius 0 they are exactly when the ends
    // share a row or a column.
    let open = [-100, -100, 200, 200];
    let tight = [0, 0, 7, 7];
    let ends: Vec<[i64; 2]> = (0..7).flat_map(|x| (0..7).map(move |y| [x, y])).collect();
    let mut checked = 0;
    for &from in &ends {
        for &to in &ends {
            if from == to {
                continue;
            }
            let axis = Axis::new(from, to).unwrap();
            let tiles = |radius: u16, bounds: [i64; 4]| -> Vec<[i64; 2]> {
                corridor::corridor(&[from, to], radius, bounds)
                    .unwrap()
                    .into_iter()
                    .filter(|&at| axis.spans(at))
                    .collect()
            };
            for radius in 1..=8 {
                for bounds in [open, tight] {
                    assert!(
                        corridor::connected(&tiles(radius, bounds)),
                        "{from:?} {to:?} {radius} {bounds:?}"
                    );
                    checked += 1;
                }
            }
            let straight = from[0] == to[0] || from[1] == to[1];
            assert_eq!(
                corridor::connected(&tiles(0, open)),
                straight,
                "{from:?} {to:?}"
            );
        }
    }
    assert_eq!(checked, 49 * 48 * 8 * 2);
}

#[test]
fn the_covered_tiles_follow_the_recorded_direction_and_shared_heights_match() {
    // (3, 3) to (2, 1) with radius 1 covers (1, 3) and not (4, 1); the
    // reverse covers (4, 1) and not (1, 3). Every tile both cover gets the
    // same height either way.
    let (_dir, session) = fixture_with(|root| set_heights(root, |_| -9));
    let forward: BTreeMap<[i64; 2], i32> =
        plan(&session, ramp_of([3, 3], [2, 1], 1, (4, 0)), false)
            .unwrap()
            .into_iter()
            .map(|(at, _, after)| (at, after))
            .collect();
    let backward: BTreeMap<[i64; 2], i32> =
        plan(&session, ramp_of([2, 1], [3, 3], 1, (0, 4)), false)
            .unwrap()
            .into_iter()
            .map(|(at, _, after)| (at, after))
            .collect();
    assert!(forward.contains_key(&[1, 3]) && !forward.contains_key(&[4, 1]));
    assert!(backward.contains_key(&[4, 1]) && !backward.contains_key(&[1, 3]));
    let mut shared = 0;
    for (at, height) in &forward {
        if let Some(other) = backward.get(at) {
            assert_eq!(height, other, "{at:?}");
            shared += 1;
        }
    }
    assert!(shared >= 5, "{shared}");
}
