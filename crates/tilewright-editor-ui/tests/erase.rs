// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Ground erase (`decisions/0014-erase.md`): `Paint`, `PaintStroke` and
//! `FillTerrain` with `proto: None` write the empty value where the
//! catalog's `editing.terrain` entry for the grid has `erase: true`. The
//! grant, the plan and the transaction, its replay and undo, the notes,
//! and the chunks World deletes when an erase leaves them wholly empty.
use serde_json::{Value, json};
use std::{fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewLimits, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::{Action, Actor, RefusalCode, Session};

const EAST: &str = "planes/main/layers/0/0_0.jsonc";
const WEST: &str = "planes/main/layers/0/-1_0.jsonc";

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
fn open(root: &Path, actor: &str) -> Session {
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
        Actor::new(actor).unwrap(),
    )
}
fn edit_json(root: &Path, path: &str, change: impl FnOnce(&mut Value)) {
    let path = root.join(path);
    let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut value);
    fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
}
/// The neutral fixture, `configure`d, opened.
fn fixture_with(configure: impl FnOnce(&Path)) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    configure(dir.path());
    let session = open(dir.path(), "editor:prototype");
    (dir, session)
}
/// Grant erasing on the fixture's one terrain grant, `floor`.
fn grant_erase(root: &Path) {
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["editing"]["terrain"][0]["erase"] = json!(true);
    });
}
fn set_view(root: &Path, bounds: [i64; 4]) {
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["view"]["bounds"] = json!(bounds);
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
/// The committed value of plane cell `[x, y]` on ground grid `index`
/// (`0` floor, `1` edge).
fn ground(session: &Session, index: usize, [x, y]: [i64; 2]) -> Option<String> {
    let chunk = session.history().document().world().planes()["main"]
        .chunks
        .get(&(0, x.div_euclid(32), y.div_euclid(32)))?;
    let local = usize::try_from(y.rem_euclid(32) * 32 + x.rem_euclid(32)).unwrap();
    chunk.ground.get(index)?.value(local).map(str::to_owned)
}
fn floor(session: &Session, cell: [i64; 2]) -> Option<String> {
    ground(session, 0, cell)
}
fn paint(session: &Session, [x, y]: [i64; 2], proto: Option<&str>) -> Action {
    Action::Paint {
        plane: "main".into(),
        layer: 0,
        grid: "floor".into(),
        x,
        y,
        proto: proto.map(str::to_owned),
        expected: revision(session),
    }
}
fn stroke(session: &Session, grid: &str, cells: &[[i64; 2]], proto: Option<&str>) -> Action {
    Action::PaintStroke {
        plane: "main".into(),
        layer: 0,
        grid: grid.into(),
        cells: cells.to_vec(),
        proto: proto.map(str::to_owned),
        by_terrain: false,
        expected: revision(session),
    }
}
fn fill(session: &Session, at: [i64; 2], proto: Option<&str>, contiguous: bool) -> Action {
    Action::FillTerrain {
        plane: "main".into(),
        layer: 0,
        grid: "floor".into(),
        x: at[0],
        y: at[1],
        proto: proto.map(str::to_owned),
        contiguous,
        by_terrain: false,
        expected: revision(session),
    }
}
/// The sealed transaction and the notes a dry run of `action` prepares.
fn prepared(
    session: &mut Session,
    action: impl FnOnce(&Session) -> Action,
) -> (String, Vec<String>) {
    let action = action(session);
    session
        .dry_run(action, |prepared| {
            (prepared.change.sealed().to_owned(), prepared.notes.to_vec())
        })
        .unwrap()
}
/// The cells of the sealed single `terrain.set`.
fn operation_cells(sealed: &str) -> Vec<Value> {
    let sealed: Value = serde_json::from_str(sealed).unwrap();
    let operations = sealed["operations"].as_array().unwrap();
    assert_eq!(operations.len(), 1, "{sealed}");
    assert_eq!(operations[0]["op"], "terrain.set");
    operations[0]["cells"].as_array().unwrap().clone()
}
fn ats(cells: &[Value]) -> Vec<[i64; 2]> {
    cells
        .iter()
        .map(|cell| {
            let at = cell["at"].as_array().unwrap();
            [at[0].as_i64().unwrap(), at[1].as_i64().unwrap()]
        })
        .collect()
}
fn refusal(session: &mut Session, action: impl FnOnce(&Session) -> Action) -> RefusalCode {
    let action = action(session);
    let before = revision(session);
    let code = session
        .dispatch(action, &mut Records::default())
        .unwrap_err()
        .code();
    assert_eq!(revision(session), before, "a refusal changes nothing");
    code
}

#[test]
fn erasing_needs_the_grids_erase_grant() {
    for configure in [
        // No `erase` member, the form of every catalog before it.
        (|_: &Path| {}) as fn(&Path),
        // `erase: false` is the same.
        |root: &Path| {
            edit_json(root, "preview.jsonc", |catalog| {
                catalog["editing"]["terrain"][0]["erase"] = json!(false);
            });
        },
        // Erasing on another grid does not grant it on this one.
        |root: &Path| {
            edit_json(root, "preview.jsonc", |catalog| {
                catalog["editing"]["terrain"] = json!([
                    {"grid": "floor", "values": ["grass", "sand"]},
                    {"grid": "edge", "values": ["grass_edge_1"], "erase": true},
                ]);
            });
        },
    ] {
        let (_dir, mut session) = fixture_with(configure);
        assert!(!session.catalog().editing().terrain_erase.contains("floor"));
        for action in [
            paint(&session, [0, 0], None),
            stroke(&session, "floor", &[[0, 0], [4, 0]], None),
            fill(&session, [0, 0], None, true),
            fill(&session, [0, 0], None, false),
            // The grant is checked before the view, as for a value.
            paint(&session, [40, 0], None),
            fill(&session, [40, 0], None, true),
        ] {
            assert_eq!(
                refusal(&mut session, |_| action.clone()),
                RefusalCode::GrantMissing,
                "{action:?}"
            );
            assert_eq!(
                session.dry_run(action, |_| ()).unwrap_err().code(),
                RefusalCode::GrantMissing
            );
        }
        assert_eq!(
            session
                .fill_changes(&fill(&session, [0, 0], None, true))
                .unwrap_err()
                .code(),
            RefusalCode::GrantMissing
        );
        // Writing a value is granted as before.
        session
            .dry_run(paint(&session, [0, 0], Some("sand")), |_| ())
            .unwrap();
    }
}

#[test]
fn the_erase_grant_is_bounded_by_the_view_like_every_terrain_grant() {
    let (_dir, mut session) = fixture_with(grant_erase);
    assert!(session.catalog().editing().terrain_erase.contains("floor"));
    for action in [
        paint(&session, [8, 0], None),
        stroke(&session, "floor", &[[0, 0], [8, 0]], None),
        fill(&session, [0, 6], None, false),
    ] {
        assert_eq!(
            refusal(&mut session, |_| action.clone()),
            RefusalCode::ScopeOutsideView,
            "{action:?}"
        );
    }
    // A stale revision is refused as for any edit.
    let mut stale = paint(&session, [0, 0], None);
    if let Action::Paint { expected, .. } = &mut stale {
        expected[0] ^= 1;
    }
    assert_eq!(refusal(&mut session, |_| stale), RefusalCode::RevisionStale);
}

#[test]
fn a_paint_erases_one_cell_and_an_empty_cell_changes_nothing() {
    let (_dir, mut session) = fixture_with(grant_erase);
    let (sealed, _) = prepared(&mut session, |s| paint(s, [0, 0], None));
    assert_eq!(
        operation_cells(&sealed),
        [json!({"at": [0, 0], "value": null, "expect": "grass"})]
    );
    // (6, 4) holds no terrain: nothing to erase, and no chunk is touched.
    assert_eq!(floor(&session, [6, 4]), None);
    assert_eq!(
        refusal(&mut session, |s| paint(s, [6, 4], None)),
        RefusalCode::ChangeNone
    );
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    session
        .dispatch(paint(&session, [0, 0], None), &mut Records::default())
        .unwrap();
    assert_eq!(floor(&session, [0, 0]), None);
    assert_eq!(floor(&session, [1, 0]).as_deref(), Some("grass"));
    assert_eq!(
        refusal(&mut session, |s| paint(s, [0, 0], None)),
        RefusalCode::ChangeNone
    );
}

#[test]
fn a_stroke_erases_its_cells_and_leaves_out_the_empty_ones() {
    let (_dir, mut session) = fixture_with(grant_erase);
    // Grass, sand, the empty cell (6, 4) and sand again.
    let cells = [[3, 4], [4, 4], [5, 4], [6, 4], [7, 4]];
    let (sealed, notes) = prepared(&mut session, |s| stroke(s, "floor", &cells, None));
    let written = operation_cells(&sealed);
    assert_eq!(ats(&written), [[3, 4], [4, 4], [5, 4], [7, 4]]);
    assert!(written.iter().all(|cell| cell["value"].is_null()));
    assert_eq!(written[0]["expect"], "grass");
    assert_eq!(written[1]["expect"], "sand");
    // No stored tile on `edge` there, and no chunk left empty.
    assert!(notes.is_empty(), "{notes:?}");
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    let mut records = Records::default();
    session
        .dispatch(stroke(&session, "floor", &cells, None), &mut records)
        .unwrap();
    assert_eq!(records.0.len(), 1, "one stroke, one inverse");
    assert_eq!(session.history().depths(), (1, 0));
    for cell in cells {
        assert_eq!(floor(&session, cell), None, "{cell:?}");
    }
    // A second pass changes nothing.
    assert_eq!(
        refusal(&mut session, |s| stroke(s, "floor", &cells, None)),
        RefusalCode::ChangeNone
    );
    let step = session.applied_steps().last().unwrap();
    assert!(matches!(
        step.origin.unwrap().action(),
        Action::PaintStroke { proto: None, .. }
    ));
}

#[test]
fn fill_and_replace_erase_their_region_and_keep_their_matching() {
    let (_dir, mut session) = fixture_with(grant_erase);
    // Fill from sand: the sand block joined to (4, 0); (7, 4) is joined
    // around the empty cell.
    let action = fill(&session, [4, 0], None, true);
    let changes = session.fill_changes(&action).unwrap();
    let (sealed, _) = prepared(&mut session, |_| action.clone());
    assert_eq!(ats(&operation_cells(&sealed)), changes);
    assert_eq!(changes.len(), 23);
    assert!(changes.iter().all(|&[x, _]| x >= 4));
    // Replace from grass: every grass cell of the view.
    let replace = fill(&session, [0, 0], None, false);
    let replaced = session.fill_changes(&replace).unwrap();
    assert_eq!(replaced.len(), 24);
    assert!(replaced.iter().all(|&[x, _]| x < 4));
    let (sealed, _) = prepared(&mut session, |_| replace);
    assert_eq!(ats(&operation_cells(&sealed)), replaced);
    // From an empty start cell an erase changes nothing.
    let empty = fill(&session, [6, 4], None, true);
    assert_eq!(
        session.fill_changes(&empty).unwrap_err().code(),
        RefusalCode::ChangeNone
    );
    assert_eq!(refusal(&mut session, |_| empty), RefusalCode::ChangeNone);
    // Erase the sand, then fill the hole with grass from an empty cell: an
    // empty start cell still matches the empty cells joined to it.
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    session.dispatch(action, &mut Records::default()).unwrap();
    for &cell in &changes {
        assert_eq!(floor(&session, cell), None);
    }
    let refill = fill(&session, [6, 4], Some("grass"), true);
    let refilled = session.fill_changes(&refill).unwrap();
    assert_eq!(refilled.len(), 24);
    assert!(refilled.contains(&[6, 4]) && refilled.contains(&[4, 0]));
}

#[cfg(target_os = "linux")]
#[test]
fn a_recorded_erase_replays_byte_for_byte_and_undo_restores_it() {
    let (dir, mut session) = fixture_with(grant_erase);
    let chunk = dir.path().join(EAST);
    let original = fs::read(&chunk).unwrap();
    let mut records = Records::default();
    for action in [
        paint(&session, [2, 2], None),
        stroke(&session, "floor", &[[0, 0], [0, 1], [5, 5]], None),
        fill(&session, [4, 0], None, true),
        fill(&session, [0, 0], None, false),
    ] {
        session.dispatch(action, &mut records).unwrap();
        let step = session.applied_steps().last().unwrap();
        let (published, recorded) = (
            step.transaction.to_owned(),
            step.origin.unwrap().action().clone(),
        );
        let erased = fs::read(&chunk).unwrap();
        assert_ne!(erased, original);
        // Undo restores every erased value exactly.
        session.dispatch(Action::Undo, &mut records).unwrap();
        assert_eq!(fs::read(&chunk).unwrap(), original);
        // The recorded action, prepared again on the same World, is the
        // same transaction byte for byte, in this session and another.
        let (again, _) = prepared(&mut session, |_| recorded.clone());
        assert_eq!(again, published);
        let mut other = open(dir.path(), "editor:prototype");
        let (elsewhere, _) = prepared(&mut other, |_| recorded);
        assert_eq!(elsewhere, published);
        // Redo writes the same bytes as the erase did.
        session.dispatch(Action::Redo, &mut records).unwrap();
        assert_eq!(fs::read(&chunk).unwrap(), erased);
        session.dispatch(Action::Undo, &mut records).unwrap();
        assert_eq!(fs::read(&chunk).unwrap(), original);
    }
}

/// The view over both fixture chunks, with the floor erase granted and the
/// west chunk (its floor cells at x = -2 and -1, rows 0 to 2, and the
/// object `marker_negative`) changed by `west`.
fn west_fixture(west: impl FnOnce(&mut Value)) -> (tempfile::TempDir, Session) {
    fixture_with(|root| {
        grant_erase(root);
        set_view(root, [-4, 0, 12, 6]);
        edit_json(root, WEST, west);
    })
}
/// A change to the west chunk's source.
type Change = Box<dyn FnOnce(&mut Value)>;
/// Erase every floor cell of the west chunk.
const WEST_CELLS: [[i64; 2]; 6] = [[-2, 0], [-2, 1], [-2, 2], [-1, 0], [-1, 1], [-1, 2]];
fn without_objects(chunk: &mut Value) {
    chunk.as_object_mut().unwrap().remove("objects");
}
/// A zone grid holding `zone` at local row 10, column 0, else empty.
fn one_zone(zone: &str) -> Value {
    let rows: Vec<String> = (0..32)
        .map(|row| {
            if row == 10 {
                format!("{:.<32}", "a")
            } else {
                ".".repeat(32)
            }
        })
        .collect();
    json!({"palette": {"a": zone}, "rows": rows})
}

#[test]
fn an_erase_deletes_a_chunk_only_when_nothing_remains_in_it() {
    let heights = |height: i32| {
        let rows: Vec<Vec<i32>> = (0..32)
            .map(|row| {
                (0..32)
                    .map(|column| if row == 10 && column == 0 { height } else { 0 })
                    .collect()
            })
            .collect();
        json!({ "rows": rows })
    };
    let cases: [(&str, Change, bool); 5] = [
        ("an object", Box::new(|_: &mut Value| {}), false),
        (
            "a height",
            Box::new(move |chunk: &mut Value| {
                without_objects(chunk);
                chunk["terrain"]["height"] = heights(3);
            }),
            false,
        ),
        (
            "a zone",
            Box::new(|chunk: &mut Value| {
                without_objects(chunk);
                chunk["terrain"]["zone"] = one_zone("meadow.pond");
            }),
            false,
        ),
        (
            "heights all 0",
            Box::new(move |chunk: &mut Value| {
                without_objects(chunk);
                chunk["terrain"]["height"] = heights(0);
            }),
            true,
        ),
        ("nothing", Box::new(without_objects), true),
    ];
    for (what, west, deleted) in cases {
        let (dir, mut session) = west_fixture(west);
        let path = dir.path().join(WEST);
        let original = fs::read(&path).unwrap();
        // The prepared change already says whether World deletes the chunk.
        let (_, notes) = prepared(&mut session, |s| stroke(s, "floor", &WEST_CELLS, None));
        let note = notes
            .iter()
            .any(|note| note.starts_with("Deletes 1 map chunk "));
        assert_eq!(note, deleted, "with {what}: {notes:?}");
        // Publication is checked, which only Linux provides (see `session.rs`).
        if !cfg!(target_os = "linux") {
            continue;
        }
        let mut records = Records::default();
        session
            .dispatch(stroke(&session, "floor", &WEST_CELLS, None), &mut records)
            .unwrap();
        assert_eq!(session.notes(), notes, "with {what}");
        assert_eq!(path.exists(), !deleted, "with {what}");
        let present = session.history().document().world().planes()["main"]
            .chunks
            .contains_key(&(0, -1, 0));
        assert_eq!(present, !deleted, "with {what}");
        // Undo restores the chunk exactly, the deleted one included.
        session.dispatch(Action::Undo, &mut records).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original, "with {what}");
        assert_eq!(floor(&session, [-2, 0]).as_deref(), Some("grass"));
        // And redo deletes it again.
        session.dispatch(Action::Redo, &mut records).unwrap();
        assert_eq!(path.exists(), !deleted, "with {what}");
    }
}

#[test]
fn an_erase_never_creates_a_chunk() {
    // The view reaches the chunk below the fixture's, which does not exist.
    let (dir, mut session) = fixture_with(|root| {
        grant_erase(root);
        set_view(root, [0, 28, 8, 8]);
    });
    let below = dir.path().join("planes/main/layers/0/0_1.jsonc");
    assert!(!below.exists());
    assert_eq!(
        refusal(&mut session, |s| stroke(
            s,
            "floor",
            &[[0, 32], [0, 33]],
            None
        )),
        RefusalCode::ChangeNone
    );
    assert_eq!(
        refusal(&mut session, |s| paint(s, [1, 34], None)),
        RefusalCode::ChangeNone
    );
    assert_eq!(
        refusal(&mut session, |s| fill(s, [1, 34], None, false)),
        RefusalCode::ChangeNone
    );
    assert!(!below.exists());
}

/// The neutral fixture with erase granted on `floor`, and on `edge` too
/// when `edge_granted`, and hand-placed edges at (0, 0), (1, 0) and (0, 1).
fn overrides(edge_granted: bool) -> (tempfile::TempDir, Session) {
    fixture_with(|root| {
        grant_erase(root);
        if edge_granted {
            edit_json(root, "preview.jsonc", |catalog| {
                let terrain = catalog["editing"]["terrain"].as_array_mut().unwrap();
                terrain.push(json!({"grid": "edge", "values": ["grass_edge_1"], "erase": true}));
            });
        }
        edit_json(root, EAST, |chunk| {
            let mut rows = vec![".".repeat(32); 32];
            rows[0] = format!("{:.<32}", "ee");
            rows[1] = format!("{:.<32}", "e");
            chunk["terrain"]["edge"] = json!({"palette": {"e": "grass_edge_1"}, "rows": rows});
        });
    })
}

#[test]
fn erasing_the_terrain_layer_counts_the_hand_placed_tiles_left_on_its_outputs() {
    // Without erase granted on `edge`, the note does not advise an erase
    // there that would be refused; with it, it does.
    for (edge_granted, two, one) in [
        (
            false,
            "Erase: 2 erased tiles of terrain layer floor still hold hand-placed tiles on grid edge, which stay drawn; clearing them needs the catalog to grant erase on edge (editing.terrain erase).",
            "Erase: 1 erased tile of terrain layer floor still holds a hand-placed tile on grid edge, which stays drawn; clearing it needs the catalog to grant erase on edge (editing.terrain erase).",
        ),
        (
            true,
            "Erase: 2 erased tiles of terrain layer floor still hold hand-placed tiles on grid edge, which stay drawn; erase them on edge to clear them.",
            "Erase: 1 erased tile of terrain layer floor still holds a hand-placed tile on grid edge, which stays drawn; erase it on edge to clear it.",
        ),
    ] {
        let (_dir, mut session) = overrides(edge_granted);
        // (0, 0) and (0, 1) hold hand-placed edges; (1, 1) and (2, 0) do
        // not (and (1, 0), which does, is not erased).
        let cells = [[0, 0], [0, 1], [1, 1], [2, 0]];
        let (_, notes) = prepared(&mut session, |s| stroke(s, "floor", &cells, None));
        assert_eq!(notes, [two]);
        // One tile, said so.
        let (_, notes) = prepared(&mut session, |s| paint(s, [1, 0], None));
        assert_eq!(notes, [one]);
        // Painting a value says nothing of the kind.
        let (_, notes) = prepared(&mut session, |s| paint(s, [1, 0], Some("sand")));
        assert!(notes.is_empty(), "{notes:?}");
        // The advice holds: erasing on `edge` is refused exactly when the
        // note says it needs the grant.
        let clear = session.dry_run(stroke(&session, "edge", &[[0, 0]], None), |_| ());
        assert_eq!(
            clear.err().map(|error| error.code()),
            (!edge_granted).then_some(RefusalCode::GrantMissing)
        );
        // Publication is checked, which only Linux provides (see `session.rs`).
        if !cfg!(target_os = "linux") {
            continue;
        }
        session
            .dispatch(
                stroke(&session, "floor", &cells, None),
                &mut Records::default(),
            )
            .unwrap();
        assert_eq!(session.notes(), [two]);
        // Only the floor changed: the edges are still stored.
        assert_eq!(floor(&session, [0, 0]), None);
        assert_eq!(ground(&session, 1, [0, 0]).as_deref(), Some("grass_edge_1"));
        assert_eq!(ground(&session, 1, [0, 1]).as_deref(), Some("grass_edge_1"));
    }
}

#[test]
fn erasing_a_transition_output_grid_clears_the_hand_placed_tile() {
    // "Clear override": the same erase, on the grid transitions draw into.
    let (_dir, mut session) = fixture_with(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["terrain"] = json!([
                {"grid": "floor", "values": ["grass", "sand"]},
                {"grid": "edge", "values": ["grass_edge_1"], "erase": true},
            ]);
        });
        edit_json(root, EAST, |chunk| {
            let mut rows = vec![".".repeat(32); 32];
            rows[0] = format!("{:.<32}", "ee");
            chunk["terrain"]["edge"] = json!({"palette": {"e": "grass_edge_1"}, "rows": rows});
        });
    });
    let (sealed, notes) = prepared(&mut session, |s| {
        stroke(s, "edge", &[[0, 0], [1, 0], [2, 0]], None)
    });
    let sealed: Value = serde_json::from_str(&sealed).unwrap();
    assert_eq!(sealed["operations"][0]["grid"], "edge");
    assert_eq!(
        sealed["operations"][0]["cells"],
        json!([
            {"at": [0, 0], "value": null, "expect": "grass_edge_1"},
            {"at": [1, 0], "value": null, "expect": "grass_edge_1"},
        ])
    );
    assert!(notes.is_empty(), "{notes:?}");
    // The floor is not erasable here: its entry has no `erase`.
    assert_eq!(
        refusal(&mut session, |s| paint(s, [0, 0], None)),
        RefusalCode::GrantMissing
    );
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    session
        .dispatch(
            stroke(&session, "edge", &[[0, 0], [1, 0], [2, 0]], None),
            &mut Records::default(),
        )
        .unwrap();
    assert_eq!(ground(&session, 1, [0, 0]), None);
    assert_eq!(floor(&session, [0, 0]).as_deref(), Some("grass"));
}
