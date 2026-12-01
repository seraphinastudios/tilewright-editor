// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Keep walkable (`walkable` on `adjust_heights`, `flatten_heights` and
//! `smooth_heights`): the ramp clamp of `tilewright_editor_ui::walkable`,
//! with World's own `Movement::edges` as the oracle. The clamp is run on
//! generated planes (missing, empty and filled chunks; any heights, cliffs
//! included) and through the session on a temporary copy of the neutral
//! sample with a grant, generated heights and a profile `movement`; the
//! committed sample has none of them.
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::{fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{HeightGrant, PreviewCatalog, PreviewLimits, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::sculpt::{self, HeightChange};
use tilewright_editor_ui::walkable::{self, Kept};
use tilewright_editor_ui::{Action, Actor, RefusalCode, Session};
use tilewright_source::{Chunk, Grid, Move, Movement, Plane};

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
/// The sample with the range -16 to 16, heights from `height`, and,
/// with `max_step`, movement limits.
fn fixture(
    height: impl Fn([i64; 2]) -> i32,
    max_step: Option<u32>,
) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        catalog["editing"]["heights"] = json!({"min": -16, "max": 16});
    });
    set_heights(dir.path(), height);
    if let Some(max_step) = max_step {
        edit_json(dir.path(), "profile/profile.jsonc", |profile| {
            profile["movement"] = json!({"max_step": max_step, "fall_unit": 4});
        });
    }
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
/// The cells of the pending `terrain.set` on `height`: `at` to its new
/// height.
fn pending(session: &Session) -> BTreeMap<[i64; 2], i64> {
    let sealed: Value =
        serde_json::from_str(session.history().pending().unwrap().sealed()).unwrap();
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
/// The 3 x 3 block centred on (3, 3), in stroke order.
fn block() -> Vec<[i64; 2]> {
    (2..5).flat_map(|x| (2..5).map(move |y| [x, y])).collect()
}

/// Every judged side edge of `plane` with both tiles in `bounds` that
/// touches one of `changed` and is not a step both ways.
fn steep_edges(
    movement: Movement,
    plane: &Plane,
    bounds: [i64; 4],
    changed: &BTreeSet<[i64; 2]>,
) -> Vec<([i64; 2], [i64; 2], [i32; 2])> {
    let [min_x, min_y, width, height] = bounds;
    let inside = |[x, y]: [i64; 2]| {
        (min_x..min_x + width).contains(&x) && (min_y..min_y + height).contains(&y)
    };
    movement
        .edges(plane, 0)
        .filter(|edge| inside(edge.a) && inside(edge.b))
        .filter(|edge| changed.contains(&edge.a) || changed.contains(&edge.b))
        .filter(|edge| edge.a_to_b != Move::Step || edge.b_to_a != Move::Step)
        .map(|edge| (edge.a, edge.b, edge.heights))
        .collect()
}

#[test]
fn a_raise_becomes_a_ramp_from_the_tiles_around_it() {
    let (_dir, mut session) = fixture(|_| 0, Some(2));
    let action = Action::AdjustHeights {
        plane: "main".into(),
        layer: 0,
        cells: block(),
        amount: 8,
        walkable: true,
        expected: revision(&session),
    };
    session.dispatch(action, &mut Records::default()).unwrap();
    // The ring is one step from the ground (2), the centre two (4).
    let mut expected: BTreeMap<[i64; 2], i64> = block().into_iter().map(|at| (at, 2)).collect();
    expected.insert([3, 3], 4);
    assert_eq!(pending(&session), expected);
    // Review says so.
    assert!(
        session
            .pending_warnings()
            .contains(&"Kept walkable (steps of at most 2): 9 cells eased.".to_owned()),
        "{:?}",
        session.pending_warnings()
    );
    // Without walkable, the rule alone, as before.
    session
        .dispatch(Action::Cancel, &mut Records::default())
        .unwrap();
    let action = Action::AdjustHeights {
        plane: "main".into(),
        layer: 0,
        cells: block(),
        amount: 8,
        walkable: false,
        expected: revision(&session),
    };
    session.dispatch(action, &mut Records::default()).unwrap();
    assert_eq!(
        pending(&session),
        block().into_iter().map(|at| (at, 8)).collect()
    );
    assert!(
        !session
            .pending_warnings()
            .iter()
            .any(|note| note.contains("walkable"))
    );
}

#[test]
fn walkable_is_refused_without_movement_limits() {
    let (_dir, mut session) = fixture(|_| 0, None);
    let expected = revision(&session);
    for action in [
        Action::AdjustHeights {
            plane: "main".into(),
            layer: 0,
            cells: block(),
            amount: 8,
            walkable: true,
            expected,
        },
        Action::FlattenHeights {
            plane: "main".into(),
            layer: 0,
            cells: block(),
            target: 8,
            walkable: true,
            expected,
        },
        Action::SmoothHeights {
            plane: "main".into(),
            layer: 0,
            cells: block(),
            kernel: 1,
            walkable: true,
            expected,
        },
    ] {
        let error = session
            .dispatch(action, &mut Records::default())
            .unwrap_err();
        assert_eq!(error.code(), RefusalCode::TargetUnsupported);
        assert!(
            error.message().contains("no movement limits"),
            "{}",
            error.message()
        );
    }
    assert!(session.history().pending().is_none());
}

#[test]
fn an_edit_the_clamp_holds_entirely_changes_no_cell() {
    // Level steps only: a raised cell would make a step of 1 or more.
    let (_dir, mut session) = fixture(|_| 0, Some(0));
    let action = Action::AdjustHeights {
        plane: "main".into(),
        layer: 0,
        cells: block(),
        amount: 1,
        walkable: true,
        expected: revision(&session),
    };
    let error = session
        .dispatch(action, &mut Records::default())
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::ChangeNone);
    assert!(
        error.message().starts_with(
            "keeping it walkable leaves no cell to change: each of the 9 cells the edit would change is held"
        ),
        "{}",
        error.message()
    );
}

#[test]
fn a_flatten_down_is_a_ramp_too() {
    let (_dir, mut session) = fixture(|_| 0, Some(2));
    let action = Action::FlattenHeights {
        plane: "main".into(),
        layer: 0,
        cells: block(),
        target: -8,
        walkable: true,
        expected: revision(&session),
    };
    session.dispatch(action, &mut Records::default()).unwrap();
    let mut expected: BTreeMap<[i64; 2], i64> = block().into_iter().map(|at| (at, -2)).collect();
    expected.insert([3, 3], -4);
    assert_eq!(pending(&session), expected);
}

#[test]
fn each_tool_keeps_its_own_plan_walkable() {
    // Rough generated ground, -6 to 6, under max step 3.
    let rough = |[x, y]: [i64; 2]| i32::try_from((x * 5 + y * 3) % 13).unwrap() - 6;
    let (_dir, session) = fixture(rough, Some(3));
    let world = session.world();
    let catalog = session.catalog();
    let plane = &world.planes()["main"];
    let grant = catalog.editing().heights.unwrap();
    let movement = world.profile().movement.unwrap();
    let cells: Vec<[i64; 2]> = (1..7).flat_map(|x| (1..5).map(move |y| [x, y])).collect();
    let tools: [&dyn Fn(bool) -> Vec<HeightChange>; 3] = [
        &|walkable| sculpt::plan(world, catalog, "main", 0, &cells, 5, walkable).unwrap(),
        &|walkable| sculpt::flatten_plan(world, catalog, "main", 0, &cells, 9, walkable).unwrap(),
        &|walkable| {
            sculpt::smooth_plan(world, catalog, "main", 0, &cells, 1, walkable)
                .unwrap()
                .0
        },
    ];
    for (tool, plan) in tools.iter().enumerate() {
        let plain = plan(false);
        let kept = plan(true);
        assert_eq!(
            kept,
            walkable::keep(plane, catalog, 0, grant, movement, &plain),
            "tool {tool}"
        );
        // The rough ground has steep edges of its own, so the oracle is
        // asked only about the edges the edit touches.
        let after = session.world().clone();
        let mut plane = after.planes()["main"].clone();
        for &([x, y], _, height) in &kept {
            plane.chunks.get_mut(&(0, 0, 0)).unwrap().heights
                [usize::try_from(y * 32 + x).unwrap()] = height;
        }
        let touched: BTreeSet<[i64; 2]> = kept.iter().map(|(at, _, _)| *at).collect();
        assert_eq!(
            steep_edges(movement, &plane, [0, 0, 8, 6], &touched),
            Vec::new(),
            "tool {tool}"
        );
        assert_ne!(kept, plain, "tool {tool}: the clamp binds here");
    }
}

#[test]
fn smoothing_across_a_cliff_holds_the_cells_at_its_edge() {
    // A cliff of 12 east of x = 3 that runs past the stroke's rows: no
    // grading of rows 2 to 4 alone can make it walkable, so the cells at
    // its edge (x = 3 and 4) keep their heights, and x = 2, which the
    // smooth pulls up to 1, keeps within 2 of its neighbours.
    let (_dir, mut session) = fixture(|[x, _]| if x >= 4 { 12 } else { 0 }, Some(2));
    let action = Action::SmoothHeights {
        plane: "main".into(),
        layer: 0,
        cells: block(),
        kernel: 1,
        walkable: true,
        expected: revision(&session),
    };
    session.dispatch(action, &mut Records::default()).unwrap();
    assert_eq!(
        pending(&session),
        (2..5).map(|y| ([2, y], 1)).collect::<BTreeMap<_, _>>()
    );
    assert!(
        session.pending_warnings().contains(
            &"Kept walkable (steps of at most 2): 6 cells held at their height.".to_owned()
        ),
        "{:?}",
        session.pending_warnings()
    );
}

#[test]
fn a_cell_that_cannot_meet_its_neighbours_is_held() {
    // A cliff: 0 west of x = 3, 12 from x = 4; the band x = 3 lies between.
    let (_dir, mut session) = fixture(|[x, _]| if x >= 4 { 12 } else { 0 }, Some(2));
    let cells: Vec<[i64; 2]> = (0..6).map(|y| [3, y]).collect();
    let action = Action::FlattenHeights {
        plane: "main".into(),
        layer: 0,
        cells,
        target: 6,
        walkable: true,
        expected: revision(&session),
    };
    let error = session
        .dispatch(action, &mut Records::default())
        .unwrap_err();
    // Each band cell must be within 2 of 0 and of 12: no height is.
    assert_eq!(error.code(), RefusalCode::ChangeNone);
    // Four tiles x = 2..=5 between 0 at x = 1 and 12 at x = 6 cannot
    // climb 12 in five steps of 2 either. The cells at the cliff's edge
    // (x = 3 and 4) are held first; then x = 2 lies between 0 and 0 and
    // rises to 2, and x = 5 between 12 and 12 and sinks to 10.
    let cells: Vec<[i64; 2]> = (2..6).flat_map(|x| (0..6).map(move |y| [x, y])).collect();
    let action = Action::FlattenHeights {
        plane: "main".into(),
        layer: 0,
        cells,
        target: 6,
        walkable: true,
        expected: revision(&session),
    };
    session.dispatch(action, &mut Records::default()).unwrap();
    assert_eq!(
        pending(&session),
        (0..6)
            .flat_map(|y| [([2, y], 2), ([5, y], 10)])
            .collect::<BTreeMap<_, _>>()
    );
    session
        .dispatch(Action::Cancel, &mut Records::default())
        .unwrap();
    // Six tiles x = 1..=6 between 0 at x = 0 and 12 at x = 7 can: seven
    // steps of 2 climb 14.
    let cells: Vec<[i64; 2]> = (1..7).flat_map(|x| (0..6).map(move |y| [x, y])).collect();
    let action = Action::FlattenHeights {
        plane: "main".into(),
        layer: 0,
        cells: cells.clone(),
        target: 6,
        walkable: true,
        expected: revision(&session),
    };
    session.dispatch(action, &mut Records::default()).unwrap();
    let changes = pending(&session);
    // Each cell between its bounds from both sides, nearest the target.
    let row = [2, 4, 6, 6, 8, 10];
    let expected: BTreeMap<[i64; 2], i64> = (1..7)
        .flat_map(|x| (0..6).map(move |y| ([x, y], row[usize::try_from(x - 1).unwrap()])))
        .filter(|&([x, _], height)| height != if x >= 4 { 12 } else { 0 })
        .collect();
    assert_eq!(changes, expected);
    // The oracle: every judged edge touching a changed cell is a step.
    let after = session.history().pending().unwrap().world().clone();
    let plane = &after.planes()["main"];
    let touched: BTreeSet<[i64; 2]> = changes.keys().copied().collect();
    let movement = Movement {
        max_step: 2,
        fall_unit: 4,
    };
    assert_eq!(
        steep_edges(movement, plane, [0, 0, 8, 6], &touched),
        Vec::new()
    );
}

// The generated planes below: chunks of 4 x 4 tiles on a 3 x 3 grid of
// chunks, the view their 12 x 12 tiles.

const SIZE: i64 = 4;
const VIEW: [i64; 4] = [0, 0, 12, 12];

/// A small deterministic generator (xorshift64*), so the cases are the
/// same on every run.
struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
    fn between(&mut self, low: i32, high: i32) -> i32 {
        let span = u64::try_from(i64::from(high) - i64::from(low) + 1).unwrap();
        low + i32::try_from(self.below(span)).unwrap()
    }
}

/// The kind of each generated chunk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Missing,
    Empty,
    Filled,
}

/// A copy of `template` with chunk size 4 and the chunks `kinds` names,
/// heights from `height` (0 in an empty chunk, which then holds nothing).
fn generated_plane(
    template: &Plane,
    kinds: &BTreeMap<(i64, i64), Kind>,
    height: &mut dyn FnMut([i64; 2]) -> i32,
) -> Plane {
    let mut plane = template.clone();
    plane.chunk_size = 4;
    plane.chunks = BTreeMap::new();
    let tiles = usize::try_from(SIZE * SIZE).unwrap();
    for (&(cx, cy), kind) in kinds {
        let heights = (0..SIZE * SIZE)
            .map(|index| match kind {
                Kind::Filled => height([cx * SIZE + index % SIZE, cy * SIZE + index / SIZE]),
                _ => 0,
            })
            .collect();
        let zones = Grid {
            palette: vec!["meadow".into()],
            cells: vec![u16::from(*kind == Kind::Filled); tiles],
        };
        let chunk = Chunk {
            path: String::new(),
            ground: Vec::new(),
            heights,
            zones,
            objects: Vec::new(),
        };
        match kind {
            Kind::Missing => {}
            _ => {
                plane.chunks.insert((0, cx, cy), chunk);
            }
        }
    }
    plane
}

fn cell_height(plane: &Plane, [x, y]: [i64; 2]) -> Option<i32> {
    tilewright_editor_ui::heights::cell_height(plane, 0, x, y)
}

/// `plane` with `changes` written.
fn applied(plane: &Plane, changes: &[HeightChange]) -> Plane {
    let mut plane = plane.clone();
    for &([x, y], _, after) in changes {
        let chunk = plane
            .chunks
            .get_mut(&(0, x.div_euclid(SIZE), y.div_euclid(SIZE)))
            .unwrap();
        let index = usize::try_from(y.rem_euclid(SIZE) * SIZE + x.rem_euclid(SIZE)).unwrap();
        chunk.heights[index] = after;
    }
    plane
}

fn catalog() -> PreviewCatalog {
    let (_dir, session) = fixture(|_| 0, Some(1));
    session
        .catalog()
        .with_view_bounds(VIEW, PreviewLimits::default())
        .unwrap()
}

#[test]
fn every_edge_a_walkable_edit_touches_is_a_step_on_generated_planes() {
    let catalog = catalog();
    let template = open_template();
    let mut random = Random(0x5eed_1234_abcd_0001);
    let (mut eased, mut held, mut kept_cases) = (0usize, 0usize, 0usize);
    for case in 0..400 {
        let mut kinds = BTreeMap::new();
        for cx in 0..3 {
            for cy in 0..3 {
                let kind = match random.below(10) {
                    0 => Kind::Missing,
                    1 | 2 => Kind::Empty,
                    _ => Kind::Filled,
                };
                kinds.insert((cx, cy), kind);
            }
        }
        // Rough ground: a slope with noise, cliffs now and then.
        let base = random.between(-8, 8);
        let noise = random.between(0, 6);
        let cliffs = random.below(3) == 0;
        let mut ground = |[x, y]: [i64; 2]| {
            let cliff = if cliffs && x >= 6 { 30 } else { 0 };
            base + i32::try_from((x + y) % 5).unwrap() + random.between(0, noise) + cliff
        };
        let plane = generated_plane(&template, &kinds, &mut ground);
        let max_step = [0, 1, 2, 3, 5, 12][usize::try_from(random.below(6)).unwrap()];
        let movement = Movement {
            max_step,
            fall_unit: 3,
        };
        let grant = HeightGrant {
            min: random.between(-40, -10),
            max: random.between(10, 40),
        };
        // The edit: a random set of cells of chunks that exist, each with a
        // wish in the range other than its height, as a rule makes one.
        let mut changes: Vec<HeightChange> = Vec::new();
        let wish_kind = random.below(3);
        let target = random.between(grant.min, grant.max);
        let amount = random.between(-12, 12);
        for x in 0..12 {
            for y in 0..12 {
                if random.below(3) != 0 {
                    continue;
                }
                let Some(before) = cell_height(&plane, [x, y]) else {
                    continue;
                };
                let after = match wish_kind {
                    0 => target,
                    1 => (before + amount).clamp(grant.min, grant.max),
                    _ => random.between(grant.min, grant.max),
                };
                if after != before {
                    changes.push(([x, y], before, after));
                }
            }
        }
        let kept = walkable::keep(&plane, &catalog, 0, grant, movement, &changes);
        // A subset, in order, each within the range and changed.
        let wished: BTreeMap<[i64; 2], (i32, i32)> = changes
            .iter()
            .map(|&(at, before, after)| (at, (before, after)))
            .collect();
        let mut last = None;
        for &(at, before, after) in &kept {
            assert_eq!(wished[&at].0, before, "case {case}");
            assert_ne!(after, before, "case {case}");
            assert!(grant.contains(after), "case {case}");
            let position = changes.iter().position(|(c, _, _)| *c == at).unwrap();
            assert!(last < Some(position), "case {case}: order kept");
            last = Some(position);
        }
        // The oracle.
        let after = applied(&plane, &kept);
        let touched: BTreeSet<[i64; 2]> = kept.iter().map(|(at, _, _)| *at).collect();
        assert_eq!(
            steep_edges(movement, &after, VIEW, &touched),
            Vec::new(),
            "case {case}: max_step {max_step}, kinds {kinds:?}"
        );
        // The order of the changes does not change the result.
        let mut reversed = changes.clone();
        reversed.reverse();
        let mut again = walkable::keep(&plane, &catalog, 0, grant, movement, &reversed);
        again.reverse();
        assert_eq!(again, kept, "case {case}");
        // A cell no bound reaches keeps the rule's height: with no limit,
        // nothing is clamped.
        let free = Movement {
            max_step: u32::MAX,
            fall_unit: 3,
        };
        assert_eq!(
            walkable::keep(&plane, &catalog, 0, grant, free, &changes),
            changes,
            "case {case}"
        );
        let counts = Kept::of(&changes, &kept);
        eased += counts.eased;
        held += counts.held;
        kept_cases += usize::from(!kept.is_empty());
    }
    // The cases exercised both easing and holding, and many kept cells.
    assert!(
        eased > 1000 && held > 1000 && kept_cases > 200,
        "{eased} {held} {kept_cases}"
    );
}

/// The neutral sample's main plane, a template for generated ones.
fn open_template() -> Plane {
    let (_dir, session) = fixture(|_| 0, Some(1));
    session.world().planes()["main"].clone()
}

#[test]
fn the_ramp_is_the_tightest_bound_through_tiles_that_exist() {
    let catalog = catalog();
    let template = open_template();
    let movement = Movement {
        max_step: 2,
        fall_unit: 3,
    };
    let grant = HeightGrant { min: -40, max: 40 };
    // Chunk (1, 0) is missing; every other chunk is filled with 0.
    let mut kinds: BTreeMap<(i64, i64), Kind> = BTreeMap::new();
    for cx in 0..3 {
        for cy in 0..3 {
            kinds.insert((cx, cy), Kind::Filled);
        }
    }
    kinds.insert((1, 0), Kind::Missing);
    let plane = generated_plane(&template, &kinds, &mut |_| 0);
    // Raise (8, 0), (9, 0) and (8, 1) by 20, in chunk (2, 0).
    let changes = vec![([8, 0], 0, 20), ([9, 0], 0, 20), ([8, 1], 0, 20)];
    // (8, 0) has no unchanged neighbour: (7, 0) is in the missing chunk
    // and (8, -1) outside the view, so its bound is two steps, 4.
    assert_eq!(
        walkable::keep(&plane, &catalog, 0, grant, movement, &changes),
        vec![([8, 0], 0, 4), ([9, 0], 0, 2), ([8, 1], 0, 2)]
    );
    // Every tile of chunk (2, 0) raised: the bound comes from the chunks
    // below it (y = 4), through tiles that exist, never across the missing
    // chunk (1, 0); a cell d steps from row 4 may be 2·d.
    let all: Vec<HeightChange> = (8..12)
        .flat_map(|x| (0..4).map(move |y| ([x, y], 0, 20)))
        .collect();
    let kept = walkable::keep(&plane, &catalog, 0, grant, movement, &all);
    for &([x, y], _, after) in &kept {
        // Distance from the nearest unchanged tile (x, 4), or from (7, y)
        // in chunk (1, 0), which is missing and so does not count.
        let d = 4 - y;
        assert_eq!(after, i32::try_from(2 * d).unwrap(), "({x}, {y})");
    }
    assert_eq!(kept.len(), 16);
}

#[test]
fn an_empty_chunk_breaks_paths_unless_the_edit_changes_it() {
    let catalog = catalog();
    let template = open_template();
    let movement = Movement {
        max_step: 1,
        fall_unit: 3,
    };
    let grant = HeightGrant { min: -40, max: 40 };
    // A row of chunks along y = 0: filled at 10, empty, filled at 0. The
    // empty chunk's tiles are 0 and judged by nothing.
    let mut kinds = BTreeMap::new();
    kinds.insert((0, 0), Kind::Filled);
    kinds.insert((1, 0), Kind::Empty);
    kinds.insert((2, 0), Kind::Filled);
    let mut height = |[x, _]: [i64; 2]| if x < 4 { 10 } else { 0 };
    let plane = generated_plane(&template, &kinds, &mut height);
    // Lowering (3, 1), next to the empty chunk, to 0: only (2, 1), (3, 0)
    // and (3, 2) at 10 bound it, so it stays at 9.
    let changes = vec![([3, 1], 10, 0)];
    assert_eq!(
        walkable::keep(&plane, &catalog, 0, grant, movement, &changes),
        vec![([3, 1], 10, 9)]
    );
    // Raising (5, 1), inside the empty chunk, to 5: the chunk then holds
    // content, so it counts as present: its tiles at 0 bound the cell to
    // 1.
    let changes = vec![([5, 1], 0, 5)];
    assert_eq!(
        walkable::keep(&plane, &catalog, 0, grant, movement, &changes),
        vec![([5, 1], 0, 1)]
    );
    // Raising (4, 1) to 5, next to (3, 1) at 10: the chunk's tiles at 0
    // bound it to 1, (3, 1) to at least 9; no height meets both, so it is
    // held.
    let changes = vec![([4, 1], 0, 5)];
    assert_eq!(
        walkable::keep(&plane, &catalog, 0, grant, movement, &changes),
        Vec::new()
    );
    // A chunk gaining content makes its edges judged: after the raise of
    // (5, 1), the edge between (3, 1) at 10 and (4, 1) at 0, which the edit
    // leaves alone, is judged and steep. The clamp keeps only the edges it
    // touches.
    let after = applied(&plane, &[([5, 1], 0, 1)]);
    assert_eq!(
        steep_edges(movement, &after, VIEW, &BTreeSet::from([[4, 1]])).len(),
        1
    );
    assert_eq!(
        steep_edges(movement, &after, VIEW, &BTreeSet::from([[5, 1]])),
        Vec::new()
    );
    // Raising (8, 1), in the filled chunk east of the empty one, to 5: the
    // empty chunk is not changed, so its tiles neither bound nor join; the
    // tiles around in its own chunk (0) bound it to 1.
    let changes = vec![([8, 1], 0, 5)];
    assert_eq!(
        walkable::keep(&plane, &catalog, 0, grant, movement, &changes),
        vec![([8, 1], 0, 1)]
    );
}

#[test]
fn a_cliff_the_edit_does_not_touch_bounds_nothing() {
    let catalog = catalog();
    let template = open_template();
    let movement = Movement {
        max_step: 1,
        fall_unit: 3,
    };
    let grant = HeightGrant {
        min: -200,
        max: 200,
    };
    let mut kinds = BTreeMap::new();
    for cx in 0..3 {
        for cy in 0..3 {
            kinds.insert((cx, cy), Kind::Filled);
        }
    }
    // A cliff of 100 east of x = 5, which the edit does not touch.
    let plane = generated_plane(&template, &kinds, &mut |[x, _]| {
        if x >= 6 { 100 } else { 0 }
    });
    // Raising (3, 3) by 5: its neighbours at 0 bound it to 1. The cliff
    // top, three tiles away through unchanged ground, does not: the bound
    // follows changed cells only.
    assert_eq!(
        walkable::keep(&plane, &catalog, 0, grant, movement, &[([3, 3], 0, 5)]),
        vec![([3, 3], 0, 1)]
    );
    // Raising the whole row 3 from x = 0 to 5 by 5: each cell is next to
    // unchanged ground at 0, so each rises to 1; (5, 3) is also next to the
    // cliff top at 100, so it is held.
    let row: Vec<HeightChange> = (0..6).map(|x| ([x, 3], 0, 5)).collect();
    assert_eq!(
        walkable::keep(&plane, &catalog, 0, grant, movement, &row),
        (0..5).map(|x| ([x, 3], 0, 1)).collect::<Vec<_>>()
    );
}

#[test]
fn tiles_outside_the_view_are_never_read() {
    let template = open_template();
    let movement = Movement {
        max_step: 1,
        fall_unit: 3,
    };
    let grant = HeightGrant { min: -40, max: 40 };
    let mut kinds = BTreeMap::new();
    for cx in 0..3 {
        for cy in 0..3 {
            kinds.insert((cx, cy), Kind::Filled);
        }
    }
    let plane = generated_plane(&template, &kinds, &mut |_| 0);
    // A view of x 0 to 3 only: raising its whole column x = 3 is bounded by
    // x = 2 (one step), never by x = 4 beyond the view.
    let narrow = catalog()
        .with_view_bounds([0, 0, 4, 12], PreviewLimits::default())
        .unwrap();
    let column: Vec<HeightChange> = (0..12).map(|y| ([3, y], 0, 6)).collect();
    let kept = walkable::keep(&plane, &narrow, 0, grant, movement, &column);
    assert!(kept.iter().all(|&(_, _, after)| after == 1), "{kept:?}");
    // Its whole width raised: nothing in the view bounds it.
    let all: Vec<HeightChange> = (0..4)
        .flat_map(|x| (0..12).map(move |y| ([x, y], 0, 6)))
        .collect();
    assert_eq!(
        walkable::keep(&plane, &narrow, 0, grant, movement, &all),
        all
    );
}
