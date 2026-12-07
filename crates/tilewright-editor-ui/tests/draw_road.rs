// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Draw road (`Action::DrawRoad`, `decisions/0019-draw-road.md`): a road
//! style the catalog names, drawn along recorded points as one
//! transaction of a ground `terrain.set` (centre and bank) and a `height`
//! `terrain.set` (grade or carve). The centre and the bank ring, the
//! painting, the grade, the carve that never raises, the slope check,
//! `by_terrain`, every refusal and their order, preview against dispatch,
//! replay, undo and redo, and a continued road are checked here. The
//! fixture is a temporary copy of the neutral sample with grants, styles
//! and generated heights. Dry runs run everywhere; publication is checked
//! on Linux only.
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::{fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewLimits, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::brush::{Brush, BrushShape, segment};
use tilewright_editor_ui::corridor::{self, Axis};
use tilewright_editor_ui::draw_road::{self, StyledRoad};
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
fn styles(root: &Path, styles: Value) {
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["editing"]["road_styles"] = styles;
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
        Actor::new("agent:road").unwrap(),
    )
}
/// The generated height of plane cell `[x, y]` of chunk `0_0`: from -6 to
/// 6.
fn generated([x, y]: [i64; 2]) -> i32 {
    i32::try_from((x * 5 + y * 3) % 13).unwrap() - 6
}
/// The neutral sample with the view `[0, 0, 32, 32]` (all of chunk
/// `0_0`), every tile's floor grass, generated heights, the range -16 to
/// 16, `grass`, `sand`, `stone` and the variant `grass_edge_15` (of
/// terrain `grass`) granted on `floor`, the palette `speckle` (grass 3,
/// sand 1) and four styles:
///
/// - `cobble`: centre sand, radius 1, grade;
/// - `river`: centre stone, radius 1, a speckle bank 2 wide, carve 3;
/// - `path`: centre sand, radius 0, no heights;
/// - `meadow`: centre a speckle palette, radius 1, no heights.
///
/// Then `configure`.
fn fixture_with(configure: impl FnOnce(&Path)) -> (tempfile::TempDir, Session) {
    let dir = fixture_dir(configure);
    let session = open(dir.path());
    (dir, session)
}
/// [`fixture_with`]'s files, not yet opened.
fn fixture_dir(configure: impl FnOnce(&Path)) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    copy_tree(&fixture_world("prototype-neutral"), root);
    edit_json(root, "profile/transitions.jsonc", |transitions| {
        transitions["terrains"][1]["protos"] = json!(["grass", "grass_edge_15"]);
    });
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["view"]["bounds"] = json!([0, 0, 32, 32]);
        catalog["editing"]["terrain"] = json!([
            {"grid": "floor", "values": ["grass", "sand", "stone", "grass_edge_15"]},
        ]);
        catalog["editing"]["heights"] = json!({"min": -16, "max": 16});
        catalog["editing"]["palettes"] = json!([{"name": "speckle", "grid": "floor",
            "entries": [{"value": "grass", "weight": 3}, {"value": "sand", "weight": 1}]}]);
    });
    styles(
        root,
        json!([
            {"name": "cobble", "grid": "floor", "center": {"value": "sand"}, "radius": 1,
                "heights": "grade"},
            {"name": "river", "grid": "floor", "center": {"value": "stone"}, "radius": 1,
                "bank": {"palette": "speckle", "width": 2}, "heights": {"carve": 3}},
            {"name": "path", "grid": "floor", "center": {"value": "sand"}, "radius": 0},
            {"name": "meadow", "grid": "floor", "center": {"palette": "speckle"}, "radius": 1,
                "heights": "none"},
        ]),
    );
    edit_json(root, CHUNK, |chunk| {
        chunk["terrain"]["floor"] = json!({"palette": {"g": "grass"}, "fill": "g"});
    });
    set_heights(root, generated);
    configure(root);
    dir
}
fn fixture() -> (tempfile::TempDir, Session) {
    fixture_with(|_| {})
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
fn road(style: &str, points: &[[i64; 2]], heights: Option<&[i32]>) -> StyledRoad {
    StyledRoad {
        points: points.to_vec(),
        heights: heights.map(<[i32]>::to_vec),
        style: style.into(),
        radius: None,
        seed: None,
        check_walkable: false,
        by_terrain: false,
    }
}
fn action(session: &Session, road: &StyledRoad) -> Action {
    Action::DrawRoad {
        plane: "main".into(),
        layer: 0,
        points: road.points.clone(),
        heights: road.heights.clone(),
        style: road.style.clone(),
        radius: road.radius,
        seed: road.seed,
        check_walkable: road.check_walkable,
        by_terrain: road.by_terrain,
        expected: revision(session),
    }
}
/// The plan of `road`, owned: the ground cells (at, before, value) and
/// the heights (at, before, after).
type Owned = (
    Vec<([i64; 2], Option<String>, String)>,
    Vec<([i64; 2], i32, i32)>,
);
fn plan(session: &Session, road: &StyledRoad) -> Result<Owned, RefusalCode> {
    draw_road::plan(
        session.history().document().world(),
        session.catalog(),
        "main",
        0,
        road,
    )
    .map(|plan| {
        (
            plan.ground
                .into_iter()
                .map(|(at, before, value)| (at, before.map(str::to_owned), value.to_owned()))
                .collect(),
            plan.heights,
        )
    })
    .map_err(|error| error.code())
}
fn refusal(session: &Session, road: &StyledRoad) -> (RefusalCode, String) {
    let error = draw_road::plan(
        session.history().document().world(),
        session.catalog(),
        "main",
        0,
        road,
    )
    .unwrap_err();
    (error.code(), error.message().to_owned())
}
/// The sealed transaction a dry run of `action` prepares.
fn sealed(session: &mut Session, action: Action) -> String {
    session
        .dry_run(action, |prepared| prepared.change.sealed().to_owned())
        .unwrap()
}
/// The prepared operations, as the plan's owned form.
fn prepared(session: &mut Session, action: Action) -> Owned {
    let sealed: Value = serde_json::from_str(&sealed(session, action)).unwrap();
    let mut owned: Owned = (Vec::new(), Vec::new());
    let at = |cell: &Value| {
        [
            cell["at"][0].as_i64().unwrap(),
            cell["at"][1].as_i64().unwrap(),
        ]
    };
    let number = |value: &Value| i32::try_from(value.as_i64().unwrap()).unwrap();
    let operations = sealed["operations"].as_array().unwrap();
    for (index, operation) in operations.iter().enumerate() {
        assert_eq!(operation["op"], "terrain.set");
        if operation["grid"] == "height" {
            assert_eq!(index, operations.len() - 1, "heights come last");
            owned.1 = operation["cells"]
                .as_array()
                .unwrap()
                .iter()
                .map(|cell| (at(cell), number(&cell["expect"]), number(&cell["value"])))
                .collect();
        } else {
            assert_eq!(index, 0, "the ground comes first");
            assert_eq!(operation["grid"], "floor");
            owned.0 = operation["cells"]
                .as_array()
                .unwrap()
                .iter()
                .map(|cell| {
                    (
                        at(cell),
                        cell["expect"].as_str().map(str::to_owned),
                        cell["value"].as_str().unwrap().to_owned(),
                    )
                })
                .collect();
        }
    }
    owned
}
fn height(world: &World, [x, y]: [i64; 2]) -> i32 {
    tilewright_editor_ui::heights::cell_height(&world.planes()["main"], 0, x, y).unwrap()
}
fn floor(world: &World, [x, y]: [i64; 2]) -> Option<String> {
    let chunk = world.planes()["main"]
        .chunks
        .get(&(0, x.div_euclid(32), y.div_euclid(32)))?;
    let local = usize::try_from(y.rem_euclid(32) * 32 + x.rem_euclid(32)).unwrap();
    chunk.ground.first()?.value(local).map(str::to_owned)
}

// --- References, written from the ADR's text and sharing no code with the
// engine's rules (the line is the desktop stroke's, `brush::segment`).

/// The squares of `radius` along the lines between consecutive points,
/// inside `bounds`.
fn reference_squares(points: &[[i64; 2]], radius: u16, bounds: [i64; 4]) -> BTreeSet<[i64; 2]> {
    let [min_x, min_y, width, height] = bounds;
    let footprint = Brush {
        shape: BrushShape::Square,
        radius,
    };
    points
        .windows(2)
        .flat_map(|pair| segment(pair[0], pair[1]))
        .flat_map(|centre| footprint.footprint(centre).collect::<Vec<_>>())
        .filter(|&[x, y]| x >= min_x && x < min_x + width && y >= min_y && y < min_y + height)
        .collect()
}
/// `0 ≤ dot(c − a, b − a) ≤ L²`, or which side of the slab: -1 before,
/// 1 past.
fn reference_place(a: [i64; 2], b: [i64; 2], c: [i64; 2]) -> i8 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let dot = (c[0] - a[0]) * dx + (c[1] - a[1]) * dy;
    if dot < 0 {
        -1
    } else {
        i8::from(dot > dx * dx + dy * dy)
    }
}
/// The exact `h(a) + Δh·s/L²` rounded half upward.
fn reference_slope(a: [i64; 2], b: [i64; 2], c: [i64; 2], ha: i32, hb: i32) -> i32 {
    let (dx, dy) = (i128::from(b[0] - a[0]), i128::from(b[1] - a[1]));
    let length = dx * dx + dy * dy;
    let dot = i128::from(c[0] - a[0]) * dx + i128::from(c[1] - a[1]) * dy;
    let numerator = i128::from(hb - ha) * dot;
    let whole = numerator.div_euclid(length);
    let rounded = if 2 * (numerator - whole * length) >= length {
        whole + 1
    } else {
        whole
    };
    i32::try_from(i128::from(ha) + rounded).unwrap()
}
/// The grade, from the ADR's text: spanned by the last segment whose slab
/// holds the cell; otherwise, in a segment's own squares beyond an inner
/// point, that point's height (the last such segment); otherwise none.
fn reference_grade(
    points: &[[i64; 2]],
    heights: &[i32],
    radius: u16,
    bounds: [i64; 4],
) -> BTreeMap<[i64; 2], i32> {
    let last = points.len() - 2;
    let mut spanned = BTreeMap::new();
    let mut cornered = BTreeMap::new();
    for (i, pair) in points.windows(2).enumerate() {
        for c in reference_squares(pair, radius, bounds) {
            match reference_place(pair[0], pair[1], c) {
                0 => {
                    spanned.insert(
                        c,
                        reference_slope(pair[0], pair[1], c, heights[i], heights[i + 1]),
                    );
                }
                -1 if i > 0 => {
                    cornered.insert(c, heights[i]);
                }
                1 if i < last => {
                    cornered.insert(c, heights[i + 1]);
                }
                _ => {}
            }
        }
    }
    cornered.extend(spanned);
    cornered
}

// --- The band.

#[test]
fn the_centre_and_the_bank_ring_are_pinned() {
    let bounds = [0, 0, 32, 32];
    let points = [[2, 2], [6, 2]];
    let (centre, bank) = corridor::band(&points, 0, 1, bounds).unwrap();
    assert_eq!(centre, [[2, 2], [3, 2], [4, 2], [5, 2], [6, 2]]);
    // The ring of width 1 around the line: 7 by 3, less the line.
    assert_eq!(bank.len(), 21 - 5);
    assert!(bank.contains(&[1, 1]) && bank.contains(&[7, 3]) && bank.contains(&[1, 2]));
    // Clipped to the bounds, a ring is cut at the edge.
    let (centre, bank) = corridor::band(&[[0, 0], [0, 3]], 1, 2, bounds).unwrap();
    assert_eq!(centre.len(), 2 * 5);
    assert_eq!(bank.len(), 4 * 7 - 2 * 5);
    // Width 0 has no bank; widths past 4 and radii past 8 are refused.
    assert!(corridor::band(&points, 3, 0, bounds).unwrap().1.is_empty());
    assert_eq!(
        corridor::band(&points, 0, 5, bounds).unwrap_err().code(),
        RefusalCode::InputBudget
    );
    assert_eq!(
        corridor::band(&points, 9, 1, bounds).unwrap_err().code(),
        RefusalCode::InputBudget
    );
    // Centre and bank together count toward the cap, and are refused whole.
    let open = [i64::MIN / 2, i64::MIN / 2, i64::MAX, i64::MAX];
    assert_eq!(
        corridor::band(&[[0, 0], [1000, 0]], 0, 2, open)
            .unwrap_err()
            .code(),
        RefusalCode::InputBudget
    );
    // A view holds at most 4,096 tiles (ADR 0011), so in a road's view
    // the cap is never reached; the band refuses it all the same.
    let (centre, bank) = corridor::band(&[[0, 0], [814, 0]], 0, 2, open).unwrap();
    assert_eq!((centre.len(), bank.len()), (815, 5 * 819 - 815));
    assert_eq!(
        corridor::band(&[[0, 0], [815, 0]], 0, 2, open)
            .unwrap_err()
            .code(),
        RefusalCode::InputBudget
    );
}

#[test]
fn the_band_matches_the_reference_for_many_roads() {
    let bounds = [0, 0, 12, 10];
    let roads: [&[[i64; 2]]; 5] = [
        &[[0, 0], [11, 9]],
        &[[3, 3], [8, 3], [8, 8]],
        &[[5, 5], [1, 2], [10, 1], [6, 9]],
        &[[0, 9], [11, 0], [0, 0]],
        &[[6, 4], [7, 4]],
    ];
    for points in roads {
        for radius in 0..=3 {
            for width in 0..=4 {
                let (centre, bank) = corridor::band(points, radius, width, bounds).unwrap();
                let inner = reference_squares(points, radius, bounds);
                let outer = reference_squares(points, radius + width, bounds);
                assert_eq!(centre, inner.iter().copied().collect::<Vec<_>>());
                assert_eq!(
                    bank,
                    outer.difference(&inner).copied().collect::<Vec<_>>(),
                    "{points:?} {radius} {width}"
                );
            }
        }
    }
}

// --- Painting.

#[test]
fn a_value_centre_and_a_palette_bank_paint_their_bands() {
    let (_dir, session) = fixture();
    let mut river = road("river", &[[4, 10], [14, 10]], Some(&[0, 0]));
    river.seed = Some(4321);
    let (ground, _) = plan(&session, &river).unwrap();
    let catalog = session.catalog();
    let palette = &catalog.editing().palettes["speckle"];
    let (centre, bank) = corridor::band(&river.points, 1, 2, [0, 0, 32, 32]).unwrap();
    let mut expected = BTreeMap::new();
    for at in &centre {
        expected.insert(*at, "stone".to_owned());
    }
    for at in &bank {
        let value = tilewright_editor_ui::scatter::value(palette, 4321, 0, *at).unwrap();
        // Bank cells already holding grass are left out.
        if value != "grass" {
            expected.insert(*at, value.to_owned());
        }
    }
    let painted: BTreeMap<[i64; 2], String> = ground
        .iter()
        .map(|(at, before, value)| {
            assert_eq!(before.as_deref(), Some("grass"));
            (*at, value.clone())
        })
        .collect();
    assert_eq!(painted, expected);
    assert!(painted.values().any(|value| value == "sand"));
    // Another seed draws another bank, never another centre.
    river.seed = Some(4322);
    let (other, _) = plan(&session, &river).unwrap();
    assert_ne!(other, ground);
    assert!(
        other
            .iter()
            .filter(|(at, ..)| centre.contains(at))
            .all(|(_, _, value)| value == "stone")
    );
}

#[test]
fn a_palette_centre_draws_each_tile_from_the_seed() {
    let (_dir, session) = fixture();
    let mut meadow = road("meadow", &[[2, 2], [9, 6]], None);
    meadow.seed = Some(7);
    let (ground, heights) = plan(&session, &meadow).unwrap();
    assert!(heights.is_empty());
    let palette = &session.catalog().editing().palettes["speckle"];
    let centre = corridor::corridor(&meadow.points, 1, [0, 0, 32, 32]).unwrap();
    let drawn: Vec<[i64; 2]> = centre
        .iter()
        .copied()
        .filter(|at| tilewright_editor_ui::scatter::value(palette, 7, 0, *at) == Some("sand"))
        .collect();
    assert!(!drawn.is_empty());
    assert_eq!(ground.iter().map(|(at, ..)| *at).collect::<Vec<_>>(), drawn);
}

#[test]
fn by_terrain_keeps_a_cells_variant_of_the_painted_terrain() {
    let (_dir, session) = fixture_with(|root| {
        styles(
            root,
            json!([{"name": "lawn", "grid": "floor", "center": {"value": "grass"}, "radius": 1}]),
        );
        edit_json(root, CHUNK, |chunk| {
            let mut rows = vec![".".repeat(32); 32];
            rows[3] = format!("{:.<32}", "sssvsvss");
            chunk["terrain"]["floor"] =
                json!({"palette": {"s": "sand", "v": "grass_edge_15"}, "rows": rows});
        });
    });
    let mut lawn = road("lawn", &[[0, 3], [7, 3]], None);
    let (raw, _) = plan(&session, &lawn).unwrap();
    // By raw value every variant is overwritten, and missing cells painted.
    assert!(raw.iter().any(|(at, ..)| *at == [3, 3]));
    lawn.by_terrain = true;
    let (kept, _) = plan(&session, &lawn).unwrap();
    let left: Vec<[i64; 2]> = raw
        .iter()
        .map(|(at, ..)| *at)
        .filter(|at| !kept.iter().any(|(k, ..)| k == at))
        .collect();
    assert_eq!(left, [[3, 3], [5, 3]]);
    // A grid the transitions do not govern refuses the member.
    let (_dir, session) = fixture_with(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["terrain"] = json!([
                {"grid": "floor", "values": ["grass", "sand", "stone", "grass_edge_15"]},
                {"grid": "edge", "values": ["grass_edge_1"]},
            ]);
        });
        styles(
            root,
            json!([{"name": "rim", "grid": "edge", "center": {"value": "grass_edge_1"}, "radius": 0}]),
        );
    });
    let mut rim = road("rim", &[[0, 3], [7, 3]], None);
    rim.by_terrain = true;
    assert_eq!(plan(&session, &rim).unwrap_err(), RefusalCode::InputInvalid);
}

// --- Heights.

#[test]
fn a_two_point_grade_is_the_ramp_with_the_same_points() {
    let (_dir, session) = fixture();
    for (from, to, heights) in [
        ([2, 3], [12, 9], (0, 10)),
        ([20, 20], [5, 18], (-4, 7)),
        ([10, 2], [10, 25], (12, -12)),
    ] {
        let cobble = road("cobble", &[from, to], Some(&[heights.0, heights.1]));
        let (_, graded) = plan(&session, &cobble).unwrap();
        let ramp = tilewright_editor_ui::ramp::plan(
            session.history().document().world(),
            session.catalog(),
            "main",
            0,
            &tilewright_editor_ui::ramp::Ramp {
                from,
                to,
                radius: 1,
                from_height: heights.0,
                to_height: heights.1,
            },
            false,
        )
        .unwrap();
        assert_eq!(graded, ramp, "{from:?} {to:?}");
    }
}

#[test]
fn a_polyline_grade_matches_the_reference_and_fills_the_turns() {
    let (_dir, session) = fixture();
    let bounds = [0, 0, 32, 32];
    for (points, heights) in [
        (vec![[3, 3], [15, 3], [15, 15]], vec![0, 6, -6]),
        (
            vec![[2, 20], [10, 12], [18, 20], [26, 12]],
            vec![-3, 9, 2, 14],
        ),
        (vec![[16, 16], [4, 16], [16, 28]], vec![5, 5, -10]),
    ] {
        let grade = draw_road::grade(&points, &heights, 1, bounds).unwrap();
        assert_eq!(grade, reference_grade(&points, &heights, 1, bounds));
        // Every cell of the centre but those before the first point and
        // past the last is graded.
        let centre = corridor::corridor(&points, 1, bounds).unwrap();
        let first = Axis::new(points[0], points[1]).unwrap();
        let n = points.len();
        let end = Axis::new(points[n - 1], points[n - 2]).unwrap();
        for at in centre {
            let cap = first.before(at) || end.before(at);
            let interior = points[1..n - 1]
                .iter()
                .any(|p| (p[0] - at[0]).abs() <= 1 && (p[1] - at[1]).abs() <= 1);
            if !cap || interior {
                assert!(grade.contains_key(&at), "{points:?} {at:?}");
            }
        }
        // Each point gets exactly its height.
        for (point, h) in points.iter().zip(&heights) {
            assert_eq!(grade[point], *h);
        }
        // The plan writes the grade to every graded cell not already there.
        let cobble = road("cobble", &points, Some(&heights));
        let (_, planned) = plan(&session, &cobble).unwrap();
        let world = session.history().document().world();
        let expected: Vec<([i64; 2], i32, i32)> = grade
            .iter()
            .filter(|(at, h)| height(world, **at) != **h)
            .map(|(at, h)| (*at, height(world, *at), *h))
            .collect();
        assert_eq!(planned, expected);
    }
}

#[test]
fn a_carve_only_lowers_so_a_river_through_a_dip_stays_a_dip() {
    // Flat ground at 4 with a dip at -8 across x 10 to 12.
    let (_dir, session) = fixture_with(|root| {
        set_heights(root, |[x, _]| if (10..=12).contains(&x) { -8 } else { 4 });
    });
    let mut river = road("river", &[[2, 8], [20, 8]], Some(&[1, 1]));
    river.seed = Some(1);
    let (_, carved) = plan(&session, &river).unwrap();
    // The bed is 1: every centre cell on the flat is lowered to it, the
    // dip is never raised to it, and the bank is left.
    let world = session.history().document().world();
    for (at, before, after) in &carved {
        assert_eq!(*before, 4, "{at:?}");
        assert_eq!(*after, 1, "{at:?}");
        assert!(!(10..=12).contains(&at[0]));
        assert!((7..=9).contains(&at[1]));
    }
    for x in 10..=12 {
        assert!(carved.iter().all(|(at, ..)| at[0] != x));
        assert_eq!(height(world, [x, 8]), -8);
    }
    assert_eq!(carved.len(), 3 * (19 - 3));
    // A grade along the same points would fill the dip.
    let cobble = road("cobble", &[[2, 8], [20, 8]], Some(&[4, 4]));
    let (_, graded) = plan(&session, &cobble).unwrap();
    assert!(
        graded
            .iter()
            .any(|(at, before, after)| at[0] == 11 && *before == -8 && *after == 4)
    );
}

#[test]
fn a_carve_follows_the_recorded_bed_and_the_bed_must_lie_in_the_range() {
    let (_dir, session) = fixture_with(|root| set_heights(root, |_| 16));
    let mut river = road("river", &[[2, 4], [14, 4], [14, 16]], Some(&[10, 4, -14]));
    river.seed = Some(9);
    let (_, carved) = plan(&session, &river).unwrap();
    // The recorded heights are the bed itself, graded along the points as a
    // grade is; the depth plays no part.
    let bed = draw_road::grade(&river.points, &[10, 4, -14], 1, [0, 0, 32, 32]).unwrap();
    let expected: Vec<([i64; 2], i32, i32)> = bed.iter().map(|(at, g)| (*at, 16, *g)).collect();
    assert_eq!(carved, expected);
    // A bed outside the range is refused, never clamped.
    river.heights = Some(vec![10, 4, -17]);
    let (code, message) = refusal(&session, &river);
    assert_eq!(code, RefusalCode::GrantMissing);
    assert!(
        message.contains("road height -17 at point 3 (14, 16)"),
        "{message}"
    );
    river.heights = Some(vec![17, 4, 0]);
    let (code, message) = refusal(&session, &river);
    assert_eq!(code, RefusalCode::GrantMissing);
    assert!(
        message.contains("road height 17 at point 1 (2, 4)"),
        "{message}"
    );
}

#[test]
fn a_bed_above_the_ground_leaves_those_cells_as_they_are() {
    // Ground at 8 west of x = 10 and at 0 from there on; a bed at 4.
    let (_dir, session) = fixture_with(|root| {
        set_heights(root, |[x, _]| if x < 10 { 8 } else { 0 });
    });
    let mut river = road("river", &[[2, 8], [20, 8]], Some(&[4, 4]));
    river.seed = Some(3);
    let (ground, carved) = plan(&session, &river).unwrap();
    assert!(!ground.is_empty());
    // Only the cells above the bed are lowered; those below it stay.
    assert!(!carved.is_empty());
    for (at, before, after) in &carved {
        assert!(at[0] < 10, "{at:?}");
        assert_eq!((*before, *after), (8, 4), "{at:?}");
    }
    assert_eq!(carved.len(), 3 * (10 - 2));
    // A bed wholly above the ground changes no height; the paint remains.
    let mut high = road("river", &[[12, 8], [20, 8]], Some(&[4, 4]));
    high.seed = Some(3);
    let (ground, carved) = plan(&session, &high).unwrap();
    assert!(carved.is_empty());
    assert!(!ground.is_empty());
}

#[test]
fn the_slope_check_passes_a_walkable_grade_and_refuses_a_steep_one() {
    let (_dir, session) = fixture_with(|root| movement(root, 2));
    let mut cobble = road("cobble", &[[2, 4], [12, 4], [12, 14]], Some(&[0, 10, 0]));
    cobble.check_walkable = true;
    let checked = plan(&session, &cobble).unwrap();
    cobble.check_walkable = false;
    // A road that passes is the rule's result, byte for byte.
    assert_eq!(plan(&session, &cobble).unwrap(), checked);
    cobble.check_walkable = true;
    cobble.heights = Some(vec![0, 16, 0]);
    let (code, message) = refusal(&session, &cobble);
    assert_eq!(code, RefusalCode::TargetUnsupported);
    assert!(message.starts_with("road too steep to walk"), "{message}");
    assert!(message.contains("movement.max_step 2"), "{message}");
    // Radius 0 off an axis is not side-joined, and is refused.
    cobble.heights = Some(vec![0, 1, 0]);
    cobble.points = vec![[2, 4], [12, 9], [12, 14]];
    cobble.radius = Some(0);
    let (code, message) = refusal(&session, &cobble);
    assert_eq!(code, RefusalCode::TargetUnsupported);
    assert!(message.contains("not all joined"), "{message}");
    // Without movement limits the check is refused.
    let (_dir, session) = fixture();
    let mut cobble = road("cobble", &[[2, 4], [12, 4]], Some(&[0, 1]));
    cobble.check_walkable = true;
    assert_eq!(
        plan(&session, &cobble).unwrap_err(),
        RefusalCode::TargetUnsupported
    );
    // A style without heights has no slope to check.
    let mut path = road("path", &[[2, 4], [12, 4]], None);
    path.check_walkable = true;
    assert_eq!(
        plan(&session, &path).unwrap_err(),
        RefusalCode::InputInvalid
    );
}

#[test]
fn a_carve_can_be_checked_and_its_walls_are_exempt() {
    // A river bed 3 below flat ground: the drop to the bank is a side
    // wall, and the bed itself is level.
    let (_dir, session) = fixture_with(|root| {
        movement(root, 1);
        set_heights(root, |_| 4);
    });
    let mut river = road("river", &[[2, 8], [20, 8]], Some(&[1, 1]));
    river.seed = Some(2);
    river.check_walkable = true;
    assert!(plan(&session, &river).is_ok());
}

// --- Refusals and their order.

#[test]
fn the_roads_own_rules_come_first() {
    let (_dir, session) = fixture();
    let one = road("cobble", &[[2, 2]], Some(&[0]));
    assert_eq!(plan(&session, &one).unwrap_err(), RefusalCode::InputInvalid);
    let twice = road("cobble", &[[2, 2], [2, 2], [5, 2]], Some(&[0, 0, 0]));
    assert_eq!(
        plan(&session, &twice).unwrap_err(),
        RefusalCode::InputInvalid
    );
    let points: Vec<[i64; 2]> = (0..257).map(|x| [x % 2, 0]).collect();
    let many = road("unknown", &points, None);
    assert_eq!(plan(&session, &many).unwrap_err(), RefusalCode::InputBudget);
    let far = road("cobble", &[[0, 0], [4097, 0]], Some(&[0, 0]));
    assert_eq!(plan(&session, &far).unwrap_err(), RefusalCode::InputBudget);
    let mut wide = road("cobble", &[[0, 0], [4, 0]], Some(&[0, 0]));
    wide.radius = Some(9);
    assert_eq!(plan(&session, &wide).unwrap_err(), RefusalCode::InputBudget);
    let counted = road("cobble", &[[0, 0], [4, 0]], Some(&[0]));
    assert_eq!(
        plan(&session, &counted).unwrap_err(),
        RefusalCode::InputInvalid
    );
    let high = road("cobble", &[[0, 0], [4, 0]], Some(&[0, 1025]));
    assert_eq!(plan(&session, &high).unwrap_err(), RefusalCode::InputBudget);
    // The line over all segments: 1 + 255 × 16 = 4,081 tiles pass this
    // rule; 1 + 3 × 1,366 = 4,099 do not, and the count is named.
    let long = road("path", &[[0, 0], [1366, 0], [0, 0], [1366, 0]], None);
    let (code, message) = refusal(&session, &long);
    assert_eq!(code, RefusalCode::InputBudget);
    assert!(message.contains("covers 4099 tiles"), "{message}");
    let zigzag: Vec<[i64; 2]> = (0..256).map(|i| [16 * (i % 2), 0]).collect();
    assert!(plan(&session, &road("path", &zigzag, None)).is_ok());
    // grade itself refuses heights that are not one per point.
    assert_eq!(
        draw_road::grade(&[[0, 0], [4, 0]], &[0], 1, [0, 0, 32, 32])
            .unwrap_err()
            .code(),
        RefusalCode::InputInvalid
    );
    // A corridor without points is input.invalid before its radius.
    assert_eq!(
        corridor::corridor(&[], 9, [0, 0, 32, 32])
            .unwrap_err()
            .code(),
        RefusalCode::InputInvalid
    );
}

#[test]
fn a_point_outside_the_view_is_refused_in_the_roads_own_words() {
    let (_dir, session) = fixture();
    for (style, heights) in [("path", None), ("cobble", Some(&[0, 0][..]))] {
        let (code, message) = refusal(&session, &road(style, &[[2, 2], [40, 2]], heights));
        assert_eq!(code, RefusalCode::ScopeOutsideView);
        assert_eq!(
            message,
            "road refused: every point must be a tile of the active view"
        );
    }
}

#[test]
fn the_most_work_a_road_can_ask_for_is_bounded() {
    // A view of 4,096 x 1 tiles, a style of radius 8 with a bank 4 wide.
    // 256 points zig-zagging across the whole width are refused at once,
    // counted; 256 points zig-zagging 16 tiles (4,081 tiles of line) are
    // planned, the most line a road may have.
    let dir = fixture_dir(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["view"]["bounds"] = json!([0, 0, 4096, 1]);
        });
        styles(
            root,
            json!([{"name": "wide", "grid": "floor", "center": {"value": "sand"}, "radius": 8,
                "bank": {"value": "stone", "width": 4}, "heights": "grade"}]),
        );
    });
    let session = open(dir.path());
    let across: Vec<[i64; 2]> = (0..256).map(|i| [4095 * (i % 2), 0]).collect();
    let heights = vec![0; 256];
    let started = std::time::Instant::now();
    let (code, message) = refusal(&session, &road("wide", &across, Some(&heights)));
    assert_eq!(code, RefusalCode::InputBudget);
    assert!(message.contains("covers 1044226 tiles"), "{message}");
    let zigzag: Vec<[i64; 2]> = (0..256).map(|i| [16 * (i % 2), 0]).collect();
    let (ground, graded) = plan(&session, &road("wide", &zigzag, Some(&heights))).unwrap();
    // One row: the centre x 0 to 24 (the line 0 to 16, radius 8, clipped
    // at 0) and the bank x 25 to 28.
    assert_eq!(ground.len(), 25 + 4);
    assert!(graded.iter().all(|(_, _, after)| *after == 0));
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
}

/// A change to a road that fixes one refusal.
type Fix = Box<dyn Fn(&mut StyledRoad)>;

#[test]
fn every_refusal_comes_in_the_pinned_order() {
    let (_dir, session) = fixture_with(|root| {
        movement(root, 1);
        set_heights(root, |_| 16);
    });
    // A road breaking every later rule at once: each fix reveals the next.
    let mut bad = road("missing", &[[2, 4], [40, 4]], None);
    bad.check_walkable = true;
    let steps: Vec<(RefusalCode, &str, Fix)> = vec![
        (
            RefusalCode::GrantMissing,
            "no road style of this name",
            Box::new(|road| road.style = "river".into()),
        ),
        (
            RefusalCode::InputInvalid,
            "needs a seed",
            Box::new(|road| road.seed = Some(5)),
        ),
        (
            RefusalCode::ScopeOutsideView,
            "active view",
            Box::new(|road| road.points = vec![[2, 4], [12, 4]]),
        ),
        (
            RefusalCode::InputInvalid,
            "one height per point",
            Box::new(|road| road.heights = Some(vec![-17, 5])),
        ),
        (
            RefusalCode::GrantMissing,
            "road height -17",
            Box::new(|road| road.heights = Some(vec![0, 12])),
        ),
        (
            RefusalCode::TargetUnsupported,
            "too steep",
            Box::new(|road| road.check_walkable = false),
        ),
    ];
    for (code, words, fix) in steps {
        let (found, message) = refusal(&session, &bad);
        assert_eq!(found, code, "{message}");
        assert!(message.contains(words), "{words}: {message}");
        fix(&mut bad);
    }
    assert!(plan(&session, &bad).is_ok());
    // A seed for a style without a palette, and heights for a style
    // without heights, are refused too.
    let mut path = road("path", &[[2, 4], [12, 4]], None);
    path.seed = Some(1);
    assert!(refusal(&session, &path).1.contains("seed is null"));
    path.seed = None;
    path.heights = Some(vec![0, 0]);
    assert!(refusal(&session, &path).1.contains("heights are null"));
    // A road that changes nothing is change.none, after everything else.
    let mut session = session;
    let mut records = Records::default();
    let path = road("path", &[[2, 4], [12, 4]], None);
    if cfg!(target_os = "linux") {
        session
            .dispatch(action(&session, &path), &mut records)
            .unwrap();
        let (code, message) = refusal(&session, &path);
        assert_eq!(code, RefusalCode::ChangeNone);
        assert!(message.contains("changes nothing"), "{message}");
    }
}

#[test]
fn the_corridor_cap_refuses_whole_after_the_heights() {
    // A view of 256 x 32 tiles, loaded with a cell budget that allows it:
    // radius 8 along row 16 covers 256 x 17 = 4,352 cells, past the cap,
    // and is refused whole, after the height rules; radius 7 is kept.
    let dir = fixture_dir(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["view"]["bounds"] = json!([0, 0, 256, 32]);
        });
    });
    let document = WorldDocument::open(dir.path()).unwrap();
    let limits = PreviewLimits {
        maximum_cells: 256 * 32,
        ..PreviewLimits::default()
    };
    let (catalog, _) = loader::load(document.source(), document.world(), limits).unwrap();
    let world = document.world();
    let attempt = |radius: u16, heights: [i32; 2]| {
        let mut cobble = road("cobble", &[[0, 16], [255, 16]], Some(&heights));
        cobble.radius = Some(radius);
        draw_road::plan(world, &catalog, "main", 0, &cobble).map_err(|error| error.code())
    };
    assert_eq!(attempt(8, [0, 4]).unwrap_err(), RefusalCode::InputBudget);
    assert_eq!(attempt(8, [0, 17]).unwrap_err(), RefusalCode::GrantMissing);
    assert!(attempt(7, [0, 4]).is_ok());
}

#[test]
fn a_style_the_catalog_does_not_have_is_grant_missing() {
    // A catalog without styles: `cobble` is unknown. (A style whose grants
    // are missing never loads; the catalog reader refuses it.)
    let (_dir, session) = fixture_with(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]
                .as_object_mut()
                .unwrap()
                .remove("road_styles");
        });
    });
    let cobble = road("cobble", &[[2, 4], [12, 4]], Some(&[0, 0]));
    assert_eq!(
        plan(&session, &cobble).unwrap_err(),
        RefusalCode::GrantMissing
    );
}

// --- Preview, replay, undo and continuation.

#[test]
fn the_preview_is_the_dispatch() {
    let (_dir, mut session) = fixture();
    let mut river = road("river", &[[2, 8], [14, 8], [20, 20]], Some(&[3, 1, -2]));
    river.seed = Some(99);
    let expected = revision(&session);
    let previewed = session
        .draw_road_changes("main", 0, &river, expected)
        .map(|plan| {
            (
                plan.ground
                    .into_iter()
                    .map(|(at, before, value)| (at, before.map(str::to_owned), value.to_owned()))
                    .collect::<Vec<_>>(),
                plan.heights,
            )
        })
        .unwrap();
    assert_eq!(
        {
            let road = action(&session, &river);
            prepared(&mut session, road)
        },
        previewed
    );
    // A hovered point appended previews the road one point longer.
    let mut longer = river.clone();
    longer.points.push([26, 20]);
    longer.heights = Some(vec![3, 1, -2, -2]);
    let hovered = session
        .draw_road_changes("main", 0, &longer, expected)
        .unwrap();
    assert!(hovered.ground.len() > previewed.0.len());
    // A stale revision is refused, as a dispatch would be.
    assert_eq!(
        session
            .draw_road_changes("main", 0, &river, [0; 32])
            .unwrap_err()
            .code(),
        RefusalCode::RevisionStale
    );
}

#[test]
fn the_same_road_prepares_the_same_bytes() {
    let (_dir, mut one) = fixture();
    let (_other_dir, mut two) = fixture();
    let mut river = road("river", &[[2, 8], [14, 8], [20, 20]], Some(&[3, 1, -2]));
    river.seed = Some(5);
    let first = {
        let road = action(&one, &river);
        sealed(&mut one, road)
    };
    assert_eq!(
        {
            let road = action(&one, &river);
            sealed(&mut one, road)
        },
        first
    );
    assert_eq!(
        {
            let road = action(&two, &river);
            sealed(&mut two, road)
        },
        first
    );
    let value: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(value["operations"].as_array().unwrap().len(), 2);
}

#[test]
fn a_published_road_is_one_step_that_undoes_and_redoes_byte_for_byte() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (dir, mut session) = fixture();
    let before = fs::read(dir.path().join(CHUNK)).unwrap();
    let mut records = Records::default();
    let mut river = road("river", &[[2, 8], [14, 8], [20, 20]], Some(&[3, 1, -2]));
    river.seed = Some(5);
    let (ground, heights) = plan(&session, &river).unwrap();
    session
        .dispatch(action(&session, &river), &mut records)
        .unwrap();
    assert_eq!(session.history().depths(), (1, 0));
    assert_eq!(records.0.len(), 1);
    let world = session.history().document().world();
    for (at, _, value) in &ground {
        assert_eq!(floor(world, *at).as_deref(), Some(value.as_str()));
    }
    for (at, _, after) in &heights {
        assert_eq!(height(world, *at), *after);
    }
    let after = fs::read(dir.path().join(CHUNK)).unwrap();
    session.dispatch(Action::Undo, &mut records).unwrap();
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), before);
    assert_eq!(session.history().depths(), (0, 1));
    session.dispatch(Action::Redo, &mut records).unwrap();
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), after);
    assert_eq!(session.history().depths(), (1, 0));
}

#[test]
fn a_continued_road_joins_the_previous_one_without_a_step() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (_dir, mut session) = fixture();
    let mut records = Records::default();
    let first = road("cobble", &[[2, 10], [12, 10]], Some(&[0, 8]));
    session
        .dispatch(action(&session, &first), &mut records)
        .unwrap();
    // The second road starts at the first one's end, with the height the
    // desktop reads there, and goes on straight.
    let joint = height(session.history().document().world(), [12, 10]);
    assert_eq!(joint, 8);
    let second = road("cobble", &[[12, 10], [22, 10]], Some(&[joint, 14]));
    session
        .dispatch(action(&session, &second), &mut records)
        .unwrap();
    let world = session.history().document().world();
    // Every row across the road rises evenly through the joint: no step
    // larger than either road's own.
    for y in 9..=11 {
        let row: Vec<i32> = (2..=22).map(|x| height(world, [x, y])).collect();
        for pair in row.windows(2) {
            let rise = pair[1] - pair[0];
            assert!((0..=1).contains(&rise), "row {y}: {row:?}");
        }
        assert_eq!(height(world, [12, y]), 8);
    }
    assert_eq!(session.history().depths(), (2, 0));
}

#[test]
fn the_catalogs_bounds_are_the_engines() {
    assert_eq!(
        tilewright_editor_preview::MAXIMUM_ROAD_RADIUS,
        corridor::MAXIMUM_RADIUS
    );
    assert_eq!(
        tilewright_editor_preview::MAXIMUM_ROAD_BANK_WIDTH,
        corridor::MAXIMUM_BANK_WIDTH
    );
    assert_eq!(
        tilewright_editor_preview::MAXIMUM_ROAD_CARVE_DEPTH,
        2 * draw_road::MAXIMUM_ROAD_HEIGHT
    );
    assert_eq!(draw_road::MAXIMUM_ROAD_POINTS, 256);
}

#[test]
fn a_continued_carve_joins_the_previous_bed_without_a_step() {
    if !cfg!(target_os = "linux") {
        return;
    }
    // Flat ground at 8, the river style (carve 3): the desktop puts a new
    // bed 3 below the ground, so at 5, and a continued road starts at the
    // bed it reads at the joint.
    let (_dir, mut session) = fixture_with(|root| set_heights(root, |_| 8));
    let mut records = Records::default();
    let mut first = road("river", &[[2, 10], [12, 10]], Some(&[5, 5]));
    first.seed = Some(4);
    session
        .dispatch(action(&session, &first), &mut records)
        .unwrap();
    let joint = height(session.history().document().world(), [12, 10]);
    assert_eq!(joint, 5);
    let mut second = road("river", &[[12, 10], [22, 10]], Some(&[joint, 5]));
    second.seed = Some(4);
    session
        .dispatch(action(&session, &second), &mut records)
        .unwrap();
    let world = session.history().document().world();
    let row: Vec<i32> = (2..=22).map(|x| height(world, [x, 10])).collect();
    assert_eq!(row, vec![5; 21]);
    assert_eq!(session.history().depths(), (2, 0));
}

#[test]
fn a_road_that_changes_nothing_says_why_in_its_styles_words() {
    // Grass ground at 4 and two grass styles: one carves, one grades.
    let (_dir, session) = fixture_with(|root| {
        set_heights(root, |_| 4);
        styles(
            root,
            json!([
                {"name": "ditch", "grid": "floor", "center": {"value": "grass"}, "radius": 1,
                    "heights": {"carve": 3}},
                {"name": "lawn", "grid": "floor", "center": {"value": "grass"}, "radius": 1,
                    "heights": "grade"},
            ]),
        );
    });
    // A bed at or above the ground carves nothing.
    for bed in [4, 6] {
        let (code, message) = refusal(
            &session,
            &road("ditch", &[[2, 8], [12, 8]], Some(&[bed, bed])),
        );
        assert_eq!(code, RefusalCode::ChangeNone);
        assert!(
            message.contains("33 carved cells are already at or below the bed"),
            "{message}"
        );
    }
    let (code, message) = refusal(&session, &road("lawn", &[[2, 8], [12, 8]], Some(&[4, 4])));
    assert_eq!(code, RefusalCode::ChangeNone);
    assert!(
        message.contains("33 graded cells are already at their height"),
        "{message}"
    );
}
