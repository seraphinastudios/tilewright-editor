// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Wall pieces in styled roads (`draw_road` with a style's `walls`,
//! `decisions/0020-road-walls.md`): the 4-connected wall line, the sides
//! masks of runs, corners, T and cross joins, joining existing pieces at
//! both ends (across a window border too), skipping tiles that already
//! hold a piece, the occupied-tile warning, the cap, the refusal order,
//! preview against dispatch, replay, undo and redo as one step, the step
//! origin's uids and removing pieces one at a time. The fixture is a
//! temporary copy of the neutral sample. Dry runs run everywhere;
//! publication is checked on Linux only, as for the other kinds.
use serde_json::{Value, json};
use std::{fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewLimits, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::draw_road::{self, StyledRoad};
use tilewright_editor_ui::uid::SeededUidSource;
use tilewright_editor_ui::walls::{EAST, MAXIMUM_WALL_PIECES, NORTH, SOUTH, WEST};
use tilewright_editor_ui::{Action, Actor, RefusalCode, Session};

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
fn open_with(document: WorldDocument) -> Session {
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
        Actor::new("agent:walls").unwrap(),
    )
}
fn open(root: &Path) -> Session {
    open_with(WorldDocument::open(root).unwrap())
}
/// The wall table: a straight run along x a lamp, along y a bush, every
/// other mask a crate.
fn pieces() -> Value {
    Value::Object(
        (1..=15u8)
            .map(|mask| (mask.to_string(), json!(proto_of(mask))))
            .collect(),
    )
}
fn proto_of(mask: u8) -> &'static str {
    match mask {
        10 => "lamp",
        5 => "bush",
        _ => "crate",
    }
}
/// The neutral sample with the view `[0, 0, 32, 32]` (all of chunk
/// `0_0`), every tile's floor grass and height 0, `grass` and `sand`
/// granted on `floor`, the range -16 to 16, and three styles:
///
/// - `wall`: centre sand, radius 1, walls [`pieces`];
/// - `graded_wall`: as `wall`, with a grade;
/// - `lane`: centre sand, radius 0, no walls.
///
/// Its own objects stay: `marker_1` (3, 2), `marker_2` (1, 4), `gate_east`
/// (7, 0) and `gate_west` (0, 3). Then `configure`.
fn fixture_dir(configure: impl FnOnce(&Path)) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    copy_tree(&fixture_world("prototype-neutral"), root);
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["view"]["bounds"] = json!([0, 0, 32, 32]);
        catalog["editing"]["terrain"] = json!([{"grid": "floor", "values": ["grass", "sand"]}]);
        catalog["editing"]["heights"] = json!({"min": -16, "max": 16});
        catalog["editing"]["road_styles"] = json!([
            {"name": "wall", "grid": "floor", "center": {"value": "sand"}, "radius": 1,
                "walls": {"pieces": pieces()}},
            {"name": "graded_wall", "grid": "floor", "center": {"value": "sand"}, "radius": 1,
                "heights": "grade", "walls": {"pieces": pieces()}},
            {"name": "lane", "grid": "floor", "center": {"value": "sand"}, "radius": 0},
        ]);
    });
    edit_json(root, CHUNK, |chunk| {
        chunk["terrain"]["floor"] = json!({"palette": {"g": "grass"}, "fill": "g"});
        chunk["terrain"]["height"] = json!({"rows": vec![vec![0; 32]; 32]});
    });
    configure(root);
    dir
}
fn fixture_with(configure: impl FnOnce(&Path)) -> (tempfile::TempDir, Session) {
    let dir = fixture_dir(configure);
    let session = open(dir.path());
    (dir, session)
}
fn fixture() -> (tempfile::TempDir, Session) {
    fixture_with(|_| {})
}
/// Pieces appended to chunk `0_0`, each `(proto, plane tile, held)`, with
/// the uid `piece_<x>_<y>` and, when `held`, one inventory marker.
fn with_pieces(root: &Path, pieces: &[(&str, [i64; 2], bool)]) {
    edit_json(root, CHUNK, |chunk| {
        let list = chunk["objects"].as_array_mut().unwrap();
        for (proto, at, held) in pieces {
            let mut object = json!({"uid": format!("piece_{}_{}", at[0], at[1]), "at": at,
                "proto": proto, "layer": "item"});
            if *held {
                object["inventory"] = json!([{"proto": "marker", "layer": "item"}]);
            }
            list.push(object);
        }
    });
}
/// Objects appended to chunk `0_0`, each `(proto, plane tile)`.
fn with_objects(root: &Path, objects: &[(&str, [i64; 2])]) {
    edit_json(root, CHUNK, |chunk| {
        let list = chunk["objects"].as_array_mut().unwrap();
        for (proto, at) in objects {
            list.push(json!({"at": at, "proto": proto, "layer": "item"}));
        }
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
fn road(style: &str, points: &[[i64; 2]]) -> StyledRoad {
    StyledRoad {
        points: points.to_vec(),
        heights: None,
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
/// A piece as the plan gives it: its tile, mask and prototype.
type Piece = ([i64; 2], u8, String);
/// The wall of `road`'s plan: its pieces, skipped and occupied counts.
fn walls(session: &Session, road: &StyledRoad) -> Result<(Vec<Piece>, usize, usize), RefusalCode> {
    draw_road::plan(
        session.history().document().world(),
        session.catalog(),
        "main",
        0,
        road,
    )
    .map(|plan| {
        (
            plan.walls
                .pieces
                .iter()
                .map(|piece| (piece.at, piece.mask, piece.proto.to_owned()))
                .collect(),
            plan.walls.skipped,
            plan.walls.occupied,
        )
    })
    .map_err(|error| error.code())
}
/// The masks of `road`'s pieces, by tile.
fn masks(session: &Session, road: &StyledRoad) -> Vec<([i64; 2], u8)> {
    walls(session, road)
        .unwrap()
        .0
        .into_iter()
        .map(|(at, mask, _)| (at, mask))
        .collect()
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
/// The sealed transaction and notes a dry run of `action` prepares.
fn dry(session: &mut Session, action: Action) -> (Value, Vec<String>) {
    session
        .dry_run(action, |prepared| {
            (
                serde_json::from_str(prepared.change.sealed()).unwrap(),
                prepared.notes.to_vec(),
            )
        })
        .unwrap_or_else(|error| panic!("{} {error}", error.code()))
}
/// The `object.insert`s of a sealed transaction: tile, prototype, uid.
fn inserts(sealed: &Value) -> Vec<([i64; 2], String, String)> {
    sealed["operations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|operation| operation["op"] == "object.insert")
        .map(|operation| {
            (
                [
                    operation["at"][0].as_i64().unwrap(),
                    operation["at"][1].as_i64().unwrap(),
                ],
                operation["object"]["proto"].as_str().unwrap().to_owned(),
                operation["object"]["uid"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}
/// The prototypes and uids of the top-level objects on plane tile `at`,
/// bottom first.
fn stack(session: &Session, at: [i64; 2]) -> Vec<(String, Option<String>)> {
    let world = session.history().document().world();
    world.planes()["main"].chunks[&(0, 0, 0)]
        .objects
        .iter()
        .filter(|object| object.at.map(|[x, y]| [i64::from(x), i64::from(y)]) == Some(at))
        .map(|object| (object.proto.clone(), object.uid.clone()))
        .collect()
}

#[test]
fn a_straight_wall_has_ends_and_a_run() {
    let (_dir, session) = fixture();
    assert_eq!(
        masks(&session, &road("wall", &[[10, 6], [14, 6]])),
        [
            ([10, 6], EAST),
            ([11, 6], EAST | WEST),
            ([12, 6], EAST | WEST),
            ([13, 6], EAST | WEST),
            ([14, 6], WEST),
        ]
    );
    let (pieces, skipped, occupied) = walls(&session, &road("wall", &[[10, 8], [10, 10]])).unwrap();
    assert_eq!(
        pieces,
        [
            ([10, 8], SOUTH, "crate".to_owned()),
            ([10, 9], NORTH | SOUTH, "bush".to_owned()),
            ([10, 10], NORTH, "crate".to_owned()),
        ]
    );
    assert_eq!((skipped, occupied), (0, 0));
}

#[test]
fn corners_tees_and_crosses_come_from_the_roads_own_tiles() {
    let (_dir, session) = fixture();
    // Along row 5, down column 18, back along row 8, up column 15 across
    // row 5: a cross at (15, 5), corners at the turns.
    let crossing = masks(
        &session,
        &road("wall", &[[12, 5], [18, 5], [18, 8], [15, 8], [15, 2]]),
    );
    let at = |tile: [i64; 2]| crossing.iter().find(|(at, _)| *at == tile).unwrap().1;
    assert_eq!(at([12, 5]), EAST);
    assert_eq!(at([15, 5]), NORTH | EAST | SOUTH | WEST);
    assert_eq!(at([18, 5]), WEST | SOUTH);
    assert_eq!(at([18, 8]), NORTH | WEST);
    assert_eq!(at([15, 8]), NORTH | EAST);
    assert_eq!(at([15, 2]), SOUTH);
    assert_eq!(at([16, 5]), EAST | WEST);
    assert_eq!(crossing.len(), 7 + 3 + 3 + 6 - 1);
    // Ending on its own line: a T.
    let tee = masks(
        &session,
        &road("wall", &[[12, 12], [18, 12], [18, 14], [15, 14], [15, 12]]),
    );
    let at = |tile: [i64; 2]| tee.iter().find(|(at, _)| *at == tile).unwrap().1;
    assert_eq!(at([15, 12]), EAST | SOUTH | WEST);
    assert_eq!(at([15, 13]), NORTH | SOUTH);
}

#[test]
fn a_diagonal_wall_is_a_four_connected_staircase() {
    let (_dir, session) = fixture();
    let pieces = walls(&session, &road("wall", &[[10, 10], [13, 13]]))
        .unwrap()
        .0;
    assert_eq!(
        pieces,
        [
            ([10, 10], EAST, "crate".to_owned()),
            ([11, 10], WEST | SOUTH, "crate".to_owned()),
            ([11, 11], NORTH | EAST, "crate".to_owned()),
            ([12, 11], WEST | SOUTH, "crate".to_owned()),
            ([12, 12], NORTH | EAST, "crate".to_owned()),
            ([13, 12], WEST | SOUTH, "crate".to_owned()),
            ([13, 13], NORTH, "crate".to_owned()),
        ]
    );
    // Drawn backwards it is the same staircase.
    let back = walls(&session, &road("wall", &[[13, 13], [10, 10]]))
        .unwrap()
        .0;
    assert_eq!(back, pieces);
}

#[test]
fn tiles_holding_a_piece_are_skipped_and_other_objects_are_warned_about() {
    let (_dir, mut session) = fixture_with(|root| {
        with_objects(
            root,
            &[("crate", [12, 6]), ("stone", [13, 6]), ("lamp", [20, 6])],
        );
    });
    let wall = road("wall", &[[10, 6], [14, 6]]);
    let (pieces, skipped, occupied) = walls(&session, &wall).unwrap();
    // (12, 6) holds a crate, one of the style's pieces: skipped, and it
    // still counts for its neighbours. (13, 6) holds a stone, which is not.
    assert_eq!(
        pieces
            .iter()
            .map(|(at, mask, _)| (*at, *mask))
            .collect::<Vec<_>>(),
        [
            ([10, 6], EAST),
            ([11, 6], EAST | WEST),
            ([13, 6], EAST | WEST),
            ([14, 6], WEST),
        ]
    );
    assert_eq!((skipped, occupied), (1, 1));
    let drawn = action(&session, &wall);
    let (sealed, notes) = dry(&mut session, drawn);
    assert_eq!(inserts(&sealed).len(), 4);
    assert_eq!(
        notes[0],
        "Warning: 1 of the 4 new wall pieces lands on a tile that already holds an object; each is added on top."
    );
    assert_eq!(
        notes[1],
        "1 wall tile already holds a piece of this style and gets no new one."
    );
    // Every tile already holding a piece, on a centre already sand:
    // change.none, in the style's words.
    let (_dir, session) = fixture_with(|root| {
        with_objects(root, &[("crate", [10, 20]), ("lamp", [11, 20])]);
        edit_json(root, CHUNK, |chunk| {
            let mut rows = vec!["g".repeat(32); 32];
            // The radius-1 centre of (10, 20) to (11, 20).
            for row in &mut rows[19..=21] {
                *row = format!("{}ssss{}", "g".repeat(9), "g".repeat(19));
            }
            chunk["terrain"]["floor"] = json!({"palette": {"g": "grass", "s": "sand"},
                "rows": rows});
        });
    });
    let (code, message) = refusal(&session, &road("wall", &[[10, 20], [11, 20]]));
    assert_eq!(code, RefusalCode::ChangeNone);
    assert!(
        message.ends_with("and all 2 wall tiles already hold a piece of this style"),
        "{message}"
    );
}

/// A re-oriented piece: tile, uid, prototype before and after, mask.
type Turned = ([i64; 2], Option<String>, String, String, u8);
/// The re-oriented pieces of `road`'s plan.
fn reoriented(session: &Session, road: &StyledRoad) -> Vec<Turned> {
    draw_road::plan(
        session.history().document().world(),
        session.catalog(),
        "main",
        0,
        road,
    )
    .unwrap()
    .walls
    .reoriented
    .into_iter()
    .map(|piece| {
        (
            piece.at,
            piece.uid,
            piece.from,
            piece.to.to_owned(),
            piece.mask,
        )
    })
    .collect()
}

/// Two earlier walls along row 6: one ending at (9, 6) from the west, one
/// starting at (15, 6) going east, and a piece beside the middle.
fn continued(root: &Path) {
    with_pieces(
        root,
        &[
            ("crate", [7, 6], false),
            ("lamp", [8, 6], false),
            ("crate", [9, 6], true),
            ("crate", [15, 6], false),
            ("lamp", [16, 6], false),
            ("crate", [17, 6], false),
            ("lamp", [12, 7], false),
        ],
    );
}

#[test]
fn a_continued_wall_joins_and_re_orients_the_end_pieces_beside_it() {
    let (_dir, session) = fixture_with(continued);
    let wall = road("wall", &[[10, 6], [14, 6]]);
    // The new pieces join the old ones at both ends.
    assert_eq!(
        masks(&session, &wall),
        [
            ([10, 6], EAST | WEST),
            ([11, 6], EAST | WEST),
            ([12, 6], EAST | WEST),
            ([13, 6], EAST | WEST),
            ([14, 6], EAST | WEST),
        ]
    );
    // The old end pieces turn into runs; nothing else changes (the lamp
    // beside the middle, the other pieces of the old walls).
    assert_eq!(
        reoriented(&session, &wall),
        [
            (
                [9, 6],
                Some("piece_9_6".to_owned()),
                "crate".to_owned(),
                "lamp".to_owned(),
                EAST | WEST
            ),
            (
                [15, 6],
                Some("piece_15_6".to_owned()),
                "crate".to_owned(),
                "lamp".to_owned(),
                EAST | WEST
            ),
        ]
    );
    // Only pieces of the style join: a marker beside an end does not, and
    // is not changed.
    let (_dir, session) = fixture_with(|root| {
        with_objects(root, &[("marker", [9, 6]), ("stone", [15, 6])]);
    });
    let wall = road("wall", &[[10, 6], [14, 6]]);
    assert_eq!(
        masks(&session, &wall)
            .iter()
            .map(|(_, mask)| *mask)
            .collect::<Vec<_>>(),
        [EAST, EAST | WEST, EAST | WEST, EAST | WEST, WEST]
    );
    assert!(reoriented(&session, &wall).is_empty());
    // A piece beside an end that already has the prototype of its new mask
    // is left as it is: a lone crate turned toward the wall is still a
    // crate (an end).
    let (_dir, session) = fixture_with(|root| with_objects(root, &[("crate", [9, 6])]));
    assert!(reoriented(&session, &road("wall", &[[10, 6], [14, 6]])).is_empty());
}

#[test]
fn a_wall_continued_across_a_window_border_joins_but_never_writes_the_piece_outside_the_view() {
    let (_dir, session) = fixture_with(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["view"]["bounds"] = json!([0, 0, 16, 16]);
        });
        with_pieces(root, &[("crate", [16, 5], false), ("lamp", [17, 5], false)]);
    });
    let wall = road("wall", &[[15, 5], [15, 7]]);
    assert_eq!(
        masks(&session, &wall),
        [
            ([15, 5], EAST | SOUTH),
            ([15, 6], NORTH | SOUTH),
            ([15, 7], NORTH),
        ]
    );
    // The piece at (16, 5) is outside the view: the new end joins it (its
    // mask has EAST), but it is not re-oriented and keeps its end cap.
    assert!(reoriented(&session, &wall).is_empty());
    let mut session = session;
    let drawn = action(&session, &wall);
    let (sealed, _) = dry(&mut session, drawn);
    assert!(
        sealed["operations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|operation| operation["op"] != "set")
    );
    // The same wall with the view widened past the border turns it.
    let (_dir, session) = fixture_with(|root| {
        with_pieces(root, &[("crate", [16, 5], false), ("lamp", [17, 5], false)]);
    });
    assert_eq!(
        reoriented(&session, &wall),
        [(
            [16, 5],
            Some("piece_16_5".to_owned()),
            "crate".to_owned(),
            "lamp".to_owned(),
            EAST | WEST
        )]
    );
}

#[test]
fn a_wall_over_the_cap_is_refused_whole_after_the_corridor_and_before_the_slope() {
    // A serpentine over every tile of the 32 x 32 view: exactly the cap.
    let serpentine = |width: i64| -> Vec<[i64; 2]> {
        (0..32)
            .flat_map(|y| {
                if y % 2 == 0 {
                    [[0, y], [width - 1, y]]
                } else {
                    [[width - 1, y], [0, y]]
                }
            })
            .collect()
    };
    let (_dir, session) = fixture();
    let full = walls(&session, &road("wall", &serpentine(32))).unwrap().0;
    assert_eq!(full.len(), MAXIMUM_WALL_PIECES);
    // 33 tiles wide: 1,056 pieces, refused whole with the count.
    let (_dir, session) = fixture_with(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["view"]["bounds"] = json!([0, 0, 33, 32]);
        });
    });
    let (code, message) = refusal(&session, &road("wall", &serpentine(33)));
    assert_eq!(code, RefusalCode::InputBudget);
    assert!(
        message.contains("would place 1056 pieces and re-orient 0, more than the 1024"),
        "{message}"
    );
    // The cap comes before the walkable check: a steep graded wall over
    // the cap is refused for the cap.
    let mut steep = road("graded_wall", &serpentine(33));
    steep.heights = Some((0..64).map(|i| if i % 2 == 0 { 16 } else { -16 }).collect());
    steep.check_walkable = true;
    let (_dir, session) = fixture_with(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["view"]["bounds"] = json!([0, 0, 33, 32]);
        });
        edit_json(root, "profile/profile.jsonc", |profile| {
            profile["movement"] = json!({"max_step": 1, "fall_unit": 4});
        });
    });
    assert_eq!(refusal(&session, &steep).0, RefusalCode::InputBudget);
    // Under the cap the same road is refused for its slope.
    let mut under = road("graded_wall", &[[0, 0], [10, 0]]);
    under.heights = Some(vec![16, -16]);
    under.check_walkable = true;
    assert_eq!(refusal(&session, &under).0, RefusalCode::TargetUnsupported);
    // And a point outside the view comes before the cap.
    let mut outside = serpentine(33);
    outside.push([40, 40]);
    assert_eq!(
        refusal(&session, &road("wall", &outside)).0,
        RefusalCode::ScopeOutsideView
    );
}

#[test]
fn a_style_without_walls_places_nothing_and_writes_only_its_ground() {
    let (_dir, mut session) = fixture();
    let lane = road("lane", &[[10, 6], [14, 6]]);
    assert_eq!(walls(&session, &lane).unwrap(), (Vec::new(), 0, 0));
    let drawn = action(&session, &lane);
    let (sealed, notes) = dry(&mut session, drawn);
    assert_eq!(sealed["operations"].as_array().unwrap().len(), 1);
    assert!(inserts(&sealed).is_empty());
    assert!(notes.iter().all(|note| !note.contains("wall")), "{notes:?}");
}

#[test]
fn the_preview_is_the_dispatch_and_the_transaction_order_is_pinned() {
    let (_dir, mut session) = fixture_with(|root| {
        with_objects(root, &[("crate", [12, 6])]);
    });
    let mut graded = road("graded_wall", &[[10, 6], [14, 6], [14, 9]]);
    graded.heights = Some(vec![0, 4, 4]);
    let preview = session
        .draw_road_changes("main", 0, &graded, revision(&session))
        .unwrap();
    let previewed: Vec<([i64; 2], String)> = preview
        .walls
        .pieces
        .iter()
        .map(|piece| (piece.at, piece.proto.to_owned()))
        .collect();
    let (ground, heights) = (preview.ground.len(), preview.heights.len());
    let drawn = action(&session, &graded);
    let (sealed, _) = dry(&mut session, drawn);
    let operations = sealed["operations"].as_array().unwrap();
    // The ground, then the heights, then one insert per piece.
    assert_eq!(operations[0]["op"], "terrain.set");
    assert_eq!(operations[0]["grid"], "floor");
    assert_eq!(operations[0]["cells"].as_array().unwrap().len(), ground);
    assert_eq!(operations[1]["grid"], "height");
    assert_eq!(operations[1]["cells"].as_array().unwrap().len(), heights);
    let inserted = inserts(&sealed);
    assert_eq!(operations.len(), 2 + inserted.len());
    assert_eq!(
        inserted
            .iter()
            .map(|(at, proto, _)| (*at, proto.clone()))
            .collect::<Vec<_>>(),
        previewed
    );
    // Each insert is a placement's: on top, the grant's layer, a new uid.
    for operation in &operations[2..] {
        assert_eq!(operation["plane"], "main");
        assert_eq!(operation["layer"], 0);
        assert_eq!(operation["object"]["layer"], "item");
        assert!(
            operation["object"]["uid"]
                .as_str()
                .unwrap()
                .starts_with("o.")
        );
    }
    let mut uids: Vec<&String> = inserted.iter().map(|(_, _, uid)| uid).collect();
    uids.sort();
    uids.dedup();
    assert_eq!(uids.len(), inserted.len());
}

#[test]
fn replay_is_byte_identical_apart_from_the_generated_uids() {
    let sealed_with = |seed: u64| {
        let (_dir, mut session) = fixture();
        session.set_uid_source(Box::new(SeededUidSource::new(seed)));
        let wall = road("wall", &[[10, 6], [14, 6], [14, 9]]);
        let drawn = action(&session, &wall);
        session
            .dry_run(drawn, |prepared| prepared.change.sealed().to_owned())
            .unwrap()
    };
    let (one, same, other) = (sealed_with(1), sealed_with(1), sealed_with(2));
    // With the same uid material, the same bytes.
    assert_eq!(one, same);
    // With other material, only the uids differ, and with them the
    // digests of the files they are written into (`result`): replacing
    // each insert's uid by its index and each result digest by its index
    // gives the same bytes. The base, every terrain cell, every tile,
    // prototype and render layer, and the order are the same.
    assert_ne!(one, other);
    let blank = |text: &str| {
        let mut text = text.to_owned();
        let value: Value = serde_json::from_str(&text).unwrap();
        for (index, (_, _, uid)) in inserts(&value).iter().enumerate() {
            text = text.replace(uid.as_str(), &format!("uid-{index}"));
        }
        for (index, result) in value["result"].as_array().unwrap().iter().enumerate() {
            text = text.replace(
                result["sha256"].as_str().unwrap(),
                &format!("result-{index}"),
            );
        }
        text
    };
    assert_eq!(blank(&one), blank(&other));
    let (first, second): (Value, Value) = (
        serde_json::from_str(&one).unwrap(),
        serde_json::from_str(&other).unwrap(),
    );
    assert_eq!(first["base"], second["base"]);
}

#[test]
fn a_walled_road_is_one_step_with_its_uids_and_each_piece_is_removable() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (dir, mut session) = fixture();
    session.set_uid_source(Box::new(SeededUidSource::new(7)));
    let before = fs::read(dir.path().join(CHUNK)).unwrap();
    let mut records = Records::default();
    let wall = road("wall", &[[10, 6], [14, 6]]);
    let drawn = action(&session, &wall);
    let (sealed, _) = dry(&mut session, drawn);
    let planned = inserts(&sealed);
    session.set_uid_source(Box::new(SeededUidSource::new(7)));
    session
        .dispatch(action(&session, &wall), &mut records)
        .unwrap();
    assert_eq!(session.history().depths(), (1, 0));
    assert_eq!(records.0.len(), 1);
    // The step origin holds the uids in insertion order: the planned ones.
    let step = session.applied_steps().last().unwrap();
    let uids: Vec<String> = step.origin.unwrap().placed_objects().to_vec();
    assert_eq!(
        uids,
        planned
            .iter()
            .map(|(_, _, uid)| uid.clone())
            .collect::<Vec<_>>()
    );
    for (at, proto, uid) in &planned {
        assert_eq!(stack(&session, *at), [(proto.clone(), Some(uid.clone()))]);
    }
    // The selection is left as it was, as for a stamp.
    assert!(session.selection().is_none());
    let after = fs::read(dir.path().join(CHUNK)).unwrap();
    session.dispatch(Action::Undo, &mut records).unwrap();
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), before);
    assert_eq!(session.history().depths(), (0, 1));
    session.dispatch(Action::Redo, &mut records).unwrap();
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), after);
    assert_eq!(session.history().depths(), (1, 0));
    assert_eq!(
        session
            .applied_steps()
            .last()
            .unwrap()
            .origin
            .unwrap()
            .placed_objects(),
        uids.as_slice()
    );
    // One piece removed by its uid; the others stay.
    session
        .dispatch(
            Action::Remove {
                uid: uids[2].clone(),
                expected: revision(&session),
            },
            &mut records,
        )
        .unwrap();
    assert!(stack(&session, [12, 6]).is_empty());
    assert_eq!(stack(&session, [11, 6]).len(), 1);
    assert_eq!(stack(&session, [13, 6]).len(), 1);
    // Redrawn, the wall fills only the gap, and the gap's piece joins both
    // neighbours.
    let refill = walls(&session, &wall).unwrap();
    assert_eq!(
        refill,
        (vec![([12, 6], EAST | WEST, "lamp".to_owned())], 4, 0)
    );
}

/// The cap's worst case in an editor session, as ADR 0018 measures its
/// own: 1,024 pieces inserted into one chunk file that, with them, stays
/// just under the editor's per-document bound (1 MiB). It is accepted, and
/// fits within half of World's work limit, undo check included.
#[test]
fn the_measured_worst_case_fits_with_margin() {
    let (dir, text, document) = worst_case(MAXIMUM_WALL_PIECES);
    assert!(fs::metadata(dir.path().join(CHUNK)).unwrap().len() > 940_000);
    assert!(fits_within(
        &document,
        &text,
        tilewright_edit::limits::WORK / 2
    ));
}

/// Measures the work of a wall of `MAXIMUM_WALL_PIECES` pieces in the
/// worst case and prints the numbers the ADR records. Slow: run it with
/// `--ignored --nocapture`.
#[test]
#[ignore = "measurement for decisions/0020-road-walls.md; slow"]
fn measure_the_cap() {
    let started = std::time::Instant::now();
    let (dir, text, document) = worst_case(MAXIMUM_WALL_PIECES);
    let elapsed = started.elapsed();
    let file = fs::metadata(dir.path().join(CHUNK)).unwrap().len();
    let work = least_work(&document, &text, 1 << 20);
    let tenths = work * 1000 / tilewright_edit::limits::WORK;
    // Published, the chunk is still under the editor's bound.
    let mut session = open_with(document);
    let points = serpentine_rows(MAXIMUM_WALL_PIECES);
    let wall = road("wall", &points);
    session
        .dispatch(action(&session, &wall), &mut Records::default())
        .unwrap();
    let published = fs::metadata(dir.path().join(CHUNK)).unwrap().len();
    println!(
        "editor bound: chunk {file} bytes, {published} bytes after, {MAXIMUM_WALL_PIECES} pieces, open and dry run {elapsed:?}, least work {work} bytes ({}.{}% of {})",
        tenths / 10,
        tenths % 10,
        tilewright_edit::limits::WORK
    );

    // World's own document limit, with World's default load options,
    // which no editor front end uses.
    for count in [4i64, 8, 16] {
        let limit = tilewright_jsonc::Limits::default().max_input_bytes;
        let started = std::time::Instant::now();
        let (dir, text, document) =
            padded_case(&[[0, 0], [count - 1, 0]], limit, 1_000_000, |root| {
                WorldDocument::open(root).unwrap()
            });
        let elapsed = started.elapsed();
        let file = fs::metadata(dir.path().join(CHUNK)).unwrap().len();
        let work = least_work(&document, &text, 8 << 20);
        println!(
            "world limit: chunk {file} bytes, {count} pieces, open and dry run {elapsed:?}, least work {work} bytes"
        );
    }
}

/// A serpentine over the first `count / 32` whole rows of chunk `0_0`,
/// from row 0 down.
fn serpentine_rows(count: usize) -> Vec<[i64; 2]> {
    assert_eq!(count % 32, 0);
    let rows = i64::try_from(count / 32).unwrap();
    (0..rows)
        .flat_map(|y| {
            if y % 2 == 0 {
                [[0, y], [31, y]]
            } else {
                [[31, y], [0, y]]
            }
        })
        .collect()
}

/// Chunk `0_0` padded with markers on row 31 so that, with
/// `count` pieces inserted, it stays under the editor's 1 MiB document
/// bound; the wall a serpentine over the chunk's tiles. Returns the dir,
/// the sealed transaction of a dry run, and the document.
fn worst_case(count: usize) -> (tempfile::TempDir, String, WorldDocument) {
    let bound = tilewright_editor_document::prototype_load_options()
        .limits
        .max_input_bytes;
    // A serpentine over whole rows of the chunk, from row 0 down. The
    // padding markers on row 31 are not pieces of the style: a piece on
    // one of their tiles goes on top.
    padded_case(&serpentine_rows(count), bound, 60_000, |root| {
        WorldDocument::open_prototype(root).unwrap()
    })
}

/// Chunk `0_0` padded with markers on row 31, each string at most `line`
/// bytes, so that with a wall along `points` it stays under `bound`; the
/// document opened with `open`, and the sealed transaction of a dry run.
fn padded_case(
    points: &[[i64; 2]],
    bound: usize,
    line: usize,
    open: impl FnOnce(&Path) -> WorldDocument,
) -> (tempfile::TempDir, String, WorldDocument) {
    let count = points
        .windows(2)
        .map(|pair| {
            (pair[0][0] - pair[1][0]).unsigned_abs() + (pair[0][1] - pair[1][1]).unsigned_abs()
        })
        .sum::<u64>()
        + 1;
    let room = usize::try_from(count).unwrap() * ROOM;
    let dir = fixture_dir(|root| {
        let path = root.join(CHUNK);
        let mut chunk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let size = serde_json::to_vec_pretty(&chunk).unwrap().len();
        let mut left = bound.saturating_sub(size + room + 4096);
        let mut index = 0usize;
        while left > 400 {
            let label = (left - 300).min(line);
            chunk["objects"]
                .as_array_mut()
                .unwrap()
                .push(json!({"at": [index % 32, 31], "proto": "marker",
                    "layer": "item", "custom": {"example.org/pad": "x".repeat(label)}}));
            left = left.saturating_sub(label + 300);
            index += 1;
        }
        fs::write(path, serde_json::to_vec_pretty(&chunk).unwrap()).unwrap();
    });
    let document = open(dir.path());
    let mut session = open_with(document.clone());
    let wall = road("wall", points);
    let drawn = action(&session, &wall);
    let text = session
        .dry_run(drawn, |prepared| prepared.change.sealed().to_owned())
        .unwrap_or_else(|error| panic!("{} {error}", error.code()));
    assert_eq!(
        inserts(&serde_json::from_str(&text).unwrap()).len(),
        usize::try_from(count).unwrap()
    );
    (dir, text, document)
}

/// The bytes left free in the worst case's chunk per piece: a piece as
/// World writes it into the chunk takes fewer.
const ROOM: usize = 90;

/// Whether World plans `text` against `document` and passes its undo check
/// within `work` bytes of work.
fn fits_within(document: &WorldDocument, text: &str, work: u64) -> bool {
    let transaction = tilewright_edit::Transaction::parse("measure", text.to_owned()).unwrap();
    let options = tilewright_edit::Options {
        load: document.load_options(),
        rebase: false,
    };
    tilewright_edit::plan_from_within_detailed(
        document.source(),
        document.world(),
        &transaction,
        &options,
        tilewright_edit::Budgets::default().with_work(work),
    )
    .is_ok_and(|plan| plan.check_undo_detailed().is_ok())
}

/// The least work budget, to `step` bytes, within which `text` fits.
fn least_work(document: &WorldDocument, text: &str, step: u64) -> u64 {
    let (mut low, mut high) = (0u64, tilewright_edit::limits::WORK);
    assert!(
        fits_within(document, text, high),
        "not within World's work limit at all"
    );
    while high - low > step {
        let middle = low + (high - low) / 2;
        if fits_within(document, text, middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}

/// The object on plane tile `at` with `uid`, as World holds it.
fn object(session: &Session, uid: &str) -> tilewright_source::Object {
    let world = session.history().document().world();
    world.planes()["main"].chunks[&(0, 0, 0)]
        .objects
        .iter()
        .find(|object| object.uid.as_deref() == Some(uid))
        .unwrap()
        .clone()
}

#[test]
fn re_oriented_pieces_keep_their_uid_and_inventory_and_undo_with_the_road() {
    let (dir, mut session) = fixture_with(continued);
    let wall = road("wall", &[[10, 6], [14, 6]]);
    let drawn = action(&session, &wall);
    let (sealed, notes) = dry(&mut session, drawn);
    // After the inserts, one `set` of the prototype per re-oriented piece,
    // addressed by tile and index; the render layer is the same, so it is
    // not set.
    let sets: Vec<&Value> = sealed["operations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|operation| operation["op"] == "set")
        .collect();
    assert_eq!(
        sets,
        [
            &json!({"op": "set", "object": {"plane": "main", "layer": 0, "at": [9, 6], "index": 0},
                "pointer": ["proto"], "value": "lamp", "expect": "crate"}),
            &json!({"op": "set", "object": {"plane": "main", "layer": 0, "at": [15, 6], "index": 0},
                "pointer": ["proto"], "value": "lamp", "expect": "crate"}),
        ]
    );
    let operations = sealed["operations"].as_array().unwrap();
    assert_eq!(operations[operations.len() - 2]["op"], "set");
    assert_eq!(inserts(&sealed).len(), 5);
    assert_eq!(
        notes[0],
        "Re-orients 2 existing wall pieces of this style at or beside the wall's ends to join it, keeping their uid, fields and inventory: (9, 6), (15, 6)."
    );
    if !cfg!(target_os = "linux") {
        return;
    }
    let before = fs::read(dir.path().join(CHUNK)).unwrap();
    let held = object(&session, "piece_9_6");
    let mut records = Records::default();
    session
        .dispatch(action(&session, &wall), &mut records)
        .unwrap();
    assert_eq!(session.history().depths(), (1, 0));
    // Turned in place: the same uid, inventory, layer and place.
    let turned = object(&session, "piece_9_6");
    assert_eq!(turned.proto, "lamp");
    assert_eq!(turned.inventory, held.inventory);
    assert_eq!(turned.inventory.len(), 1);
    assert_eq!((turned.at, &turned.layer), (held.at, &held.layer));
    assert_eq!(object(&session, "piece_15_6").proto, "lamp");
    // Untouched: the piece beside the middle and the far ends.
    assert_eq!(object(&session, "piece_12_7").proto, "lamp");
    assert_eq!(object(&session, "piece_7_6").proto, "crate");
    // Not in the placed uids: those are the five new pieces.
    let placed = session
        .applied_steps()
        .last()
        .unwrap()
        .origin
        .unwrap()
        .placed_objects()
        .to_vec();
    assert_eq!(placed.len(), 5);
    assert!(placed.iter().all(|uid| !uid.starts_with("piece_")));
    // One undo restores them with the rest of the road, byte for byte.
    let after = fs::read(dir.path().join(CHUNK)).unwrap();
    session.dispatch(Action::Undo, &mut records).unwrap();
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), before);
    assert_eq!(object(&session, "piece_9_6").proto, "crate");
    session.dispatch(Action::Redo, &mut records).unwrap();
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), after);
}

#[test]
fn a_wall_redrawn_backwards_lands_on_its_own_pieces() {
    for (from, to) in [
        ([10, 10], [13, 13]),
        ([10, 10], [15, 13]),
        ([20, 4], [16, 9]),
    ] {
        let (_dir, mut session) = fixture();
        let forward = walls(&session, &road("wall", &[from, to])).unwrap().0;
        let backward = walls(&session, &road("wall", &[to, from])).unwrap().0;
        assert_eq!(forward, backward, "{from:?} {to:?}");
        if !cfg!(target_os = "linux") {
            continue;
        }
        session
            .dispatch(
                action(&session, &road("wall", &[from, to])),
                &mut Records::default(),
            )
            .unwrap();
        // Backwards over itself: every tile already holds a piece and the
        // centre is already sand.
        let (code, message) = refusal(&session, &road("wall", &[to, from]));
        assert_eq!(code, RefusalCode::ChangeNone, "{from:?} {to:?}: {message}");
    }
}

#[test]
fn every_wall_tile_is_a_centre_tile_at_radius_one_and_more() {
    // Through the engine: every piece lands on a painted centre cell.
    let (_dir, session) = fixture();
    for dx in -6i64..=6 {
        for dy in -6i64..=6 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let (a, b) = ([12, 12], [12 + dx, 12 + dy]);
            for (points, radius) in [([a, b], None), ([b, a], None), ([a, b], Some(2))] {
                let mut wall = road("wall", &points);
                wall.radius = radius;
                let plan = draw_road::plan(
                    session.history().document().world(),
                    session.catalog(),
                    "main",
                    0,
                    &wall,
                )
                .unwrap();
                let centre: std::collections::BTreeSet<[i64; 2]> =
                    plan.ground.iter().map(|(at, _, _)| *at).collect();
                for piece in &plan.walls.pieces {
                    assert!(
                        centre.contains(&piece.at),
                        "{points:?} {radius:?} {:?}",
                        piece.at
                    );
                }
            }
        }
    }
    // The rule itself, wider: the 4-connected line lies in the radius-1
    // corridor of the same two points, either way round.
    let bounds = [-100, -100, 200, 200];
    for dx in -15i64..=15 {
        for dy in -15i64..=15 {
            if dx == 0 && dy == 0 {
                continue;
            }
            for (a, b) in [([0, 0], [dx, dy]), ([dx, dy], [0, 0])] {
                let corridor =
                    tilewright_editor_ui::corridor::corridor(&[a, b], 1, bounds).unwrap();
                for tile in tilewright_editor_ui::walls::line(a, b).unwrap() {
                    assert!(corridor.contains(&tile), "{a:?} {b:?} {tile:?}");
                }
            }
        }
    }
}

#[test]
fn a_walled_road_with_radius_zero_is_refused() {
    let (_dir, session) = fixture();
    let mut wall = road("wall", &[[10, 6], [14, 6]]);
    wall.radius = Some(0);
    let (code, message) = refusal(&session, &wall);
    assert_eq!(code, RefusalCode::InputInvalid);
    assert!(message.contains("radius is at least 1"), "{message}");
    // A style without walls may still be drawn at radius 0.
    let mut lane = road("lane", &[[10, 6], [14, 6]]);
    lane.radius = Some(0);
    assert!(walls(&session, &lane).is_ok());
}

/// A V whose second leg leaves the apex along x fills a 2 x 2 block at the
/// apex, with T masks on its upper tiles (decisions/0020-road-walls.md,
/// "What remains").
#[test]
fn a_v_apex_is_a_pinned_two_by_two_block() {
    let (_dir, session) = fixture();
    let apex: Vec<([i64; 2], u8)> = masks(&session, &road("wall", &[[10, 10], [13, 13], [16, 10]]))
        .into_iter()
        .filter(|(at, _)| (13..=14).contains(&at[0]) && (12..=13).contains(&at[1]))
        .collect();
    assert_eq!(
        apex,
        [
            ([13, 12], EAST | SOUTH | WEST),
            ([13, 13], NORTH | EAST),
            ([14, 12], EAST | SOUTH | WEST),
            ([14, 13], NORTH | WEST),
        ]
    );
}

#[test]
fn a_wall_continued_from_the_old_end_tile_joins_without_an_end_cap() {
    // An earlier wall from (6, 6) to (9, 6); the new one starts on its end.
    let (_dir, session) = fixture_with(|root| {
        with_pieces(
            root,
            &[
                ("crate", [6, 6], false),
                ("lamp", [7, 6], false),
                ("lamp", [8, 6], false),
                ("crate", [9, 6], true),
            ],
        );
    });
    let wall = road("wall", &[[9, 6], [13, 6]]);
    let (pieces, skipped, _) = walls(&session, &wall).unwrap();
    assert_eq!(skipped, 1);
    assert_eq!(pieces[0], ([10, 6], EAST | WEST, "lamp".to_owned()));
    assert_eq!(
        reoriented(&session, &wall),
        [(
            [9, 6],
            Some("piece_9_6".to_owned()),
            "crate".to_owned(),
            "lamp".to_owned(),
            EAST | WEST
        )]
    );
    if !cfg!(target_os = "linux") {
        return;
    }
    // Drawn for real: the first road, then its continuation.
    let (dir, mut session) = fixture();
    session.set_uid_source(Box::new(SeededUidSource::new(11)));
    let mut records = Records::default();
    session
        .dispatch(
            action(&session, &road("wall", &[[6, 6], [9, 6]])),
            &mut records,
        )
        .unwrap();
    let end = stack(&session, [9, 6]);
    assert_eq!(end.len(), 1);
    assert_eq!(end[0].0, "crate");
    let before = fs::read(dir.path().join(CHUNK)).unwrap();
    session
        .dispatch(
            action(&session, &road("wall", &[[9, 6], [13, 6]])),
            &mut records,
        )
        .unwrap();
    // No end cap at the joint: the old end is now a run, with its uid.
    assert_eq!(
        stack(&session, [9, 6]),
        [("lamp".to_owned(), end[0].1.clone())]
    );
    for x in 7..=12 {
        assert_eq!(stack(&session, [x, 6])[0].0, "lamp", "({x}, 6)");
    }
    assert_eq!(stack(&session, [6, 6])[0].0, "crate");
    assert_eq!(stack(&session, [13, 6])[0].0, "crate");
    assert_eq!(session.history().depths(), (2, 0));
    // One undo takes the continuation away and restores the end cap.
    session.dispatch(Action::Undo, &mut records).unwrap();
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), before);
    assert_eq!(stack(&session, [9, 6]), end);
}

#[test]
fn a_piece_beside_an_end_turns_only_toward_the_end_tile() {
    // An old wall down column 10 from (10, 11); the new road starts above
    // it at (10, 10) and turns east: (10, 11) joins (10, 10) only, not
    // (11, 11), which is a wall tile that does not join it back.
    let (_dir, session) = fixture_with(|root| {
        with_pieces(
            root,
            &[
                ("crate", [10, 11], false),
                ("bush", [10, 12], false),
                ("crate", [10, 13], false),
            ],
        );
    });
    let wall = road("wall", &[[10, 10], [12, 11]]);
    assert_eq!(
        masks(&session, &wall),
        [
            ([10, 10], EAST | SOUTH),
            ([11, 10], WEST | SOUTH),
            ([11, 11], NORTH | EAST),
            ([12, 11], WEST),
        ]
    );
    assert_eq!(
        reoriented(&session, &wall),
        [(
            [10, 11],
            Some("piece_10_11".to_owned()),
            "crate".to_owned(),
            "bush".to_owned(),
            NORTH | SOUTH
        )]
    );
    // Starting on the old wall's end tile (10, 10): the piece there joins
    // the new wall; (10, 11) beside it is already joined and stays.
    let (_dir, session) = fixture_with(|root| {
        with_pieces(
            root,
            &[
                ("crate", [10, 10], false),
                ("bush", [10, 11], false),
                ("crate", [10, 12], false),
            ],
        );
    });
    // The piece at (10, 10) turns from mask S to E | S, which the table
    // also maps to a crate, so nothing is re-oriented, and (10, 11) is not
    // given an arm toward (11, 11).
    assert!(reoriented(&session, &wall).is_empty());
    assert_eq!(walls(&session, &wall).unwrap().1, 1);
}

/// The `set` operations a dry run of `road` prepares.
fn sets(session: &mut Session, road: &StyledRoad) -> Vec<Value> {
    let drawn = action(session, road);
    let (sealed, _) = dry(session, drawn);
    sealed["operations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|operation| operation["op"] == "set")
        .cloned()
        .collect()
}

#[test]
fn re_orienting_sets_the_layer_addresses_the_topmost_piece_and_adds_a_missing_layer() {
    let wall = road("wall", &[[10, 6], [14, 6]]);
    // The new prototype's grant names another render layer: it is set too.
    let (_dir, mut session) = fixture_with(|root| {
        continued(root);
        edit_json(root, "preview.jsonc", |catalog| {
            for grant in catalog["editing"]["objects"].as_array_mut().unwrap() {
                if grant["proto"] == "lamp" {
                    grant["layer"] = json!("edge");
                }
            }
        });
    });
    let at =
        |x: i64, index: usize| json!({"plane": "main", "layer": 0, "at": [x, 6], "index": index});
    assert_eq!(
        sets(&mut session, &wall),
        [
            json!({"op": "set", "object": at(9, 0), "pointer": ["proto"], "value": "lamp", "expect": "crate"}),
            json!({"op": "set", "object": at(9, 0), "pointer": ["layer"], "value": "edge", "expect": "item"}),
            json!({"op": "set", "object": at(15, 0), "pointer": ["proto"], "value": "lamp", "expect": "crate"}),
            json!({"op": "set", "object": at(15, 0), "pointer": ["layer"], "value": "edge", "expect": "item"}),
        ]
    );
    // A stack: only the topmost piece of the style turns, by its index.
    // A piece without a layer gains one.
    let (_dir, mut session) = fixture_with(|root| {
        with_objects(root, &[("marker", [9, 6]), ("crate", [9, 6])]);
        with_pieces(root, &[("lamp", [8, 6], false), ("crate", [9, 6], false)]);
        edit_json(root, CHUNK, |chunk| {
            chunk["objects"]
                .as_array_mut()
                .unwrap()
                .push(json!({"uid": "bare", "at": [15, 6], "proto": "crate"}));
        });
        with_pieces(root, &[("lamp", [16, 6], false)]);
    });
    assert_eq!(
        sets(&mut session, &wall),
        [
            json!({"op": "set", "object": at(9, 2), "pointer": ["proto"], "value": "lamp", "expect": "crate"}),
            json!({"op": "set", "object": at(15, 0), "pointer": ["proto"], "value": "lamp", "expect": "crate"}),
            json!({"op": "set", "object": at(15, 0), "pointer": ["layer"], "value": "item"}),
        ]
    );
    let world = session.history().document().world();
    let stacked: Vec<&str> = world.planes()["main"].chunks[&(0, 0, 0)]
        .objects
        .iter()
        .filter(|object| object.at == Some([9, 6]))
        .map(|object| object.proto.as_str())
        .collect();
    assert_eq!(stacked, ["marker", "crate", "crate"]);
}

#[test]
fn the_moved_view_window_decides_which_pieces_are_re_oriented() {
    // An old wall ending at (15, 5) from the west; the new one starts
    // beside it at (16, 5) and runs east. The catalog lets the view move
    // anywhere on the plane.
    let (_dir, mut session) = fixture_with(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["area"] = json!("plane");
        });
        with_pieces(root, &[("lamp", [14, 5], false), ("crate", [15, 5], false)]);
    });
    let wall = road("wall", &[[16, 5], [18, 5]]);
    // The window moved to start at x = 16: (15, 5) is outside it. The new
    // end joins it, read only, and it is not written.
    session.move_view([16, 0, 16, 16]).unwrap();
    assert_eq!(masks(&session, &wall)[0], ([16, 5], EAST | WEST));
    assert!(reoriented(&session, &wall).is_empty());
    assert!(sets(&mut session, &wall).is_empty());
    // The window moved to hold both: (15, 5) turns from an end to a run.
    session.move_view([8, 0, 16, 16]).unwrap();
    assert_eq!(masks(&session, &wall)[0], ([16, 5], EAST | WEST));
    assert_eq!(
        reoriented(&session, &wall),
        [(
            [15, 5],
            Some("piece_15_5".to_owned()),
            "crate".to_owned(),
            "lamp".to_owned(),
            EAST | WEST
        )]
    );
    assert_eq!(sets(&mut session, &wall).len(), 1);
}
