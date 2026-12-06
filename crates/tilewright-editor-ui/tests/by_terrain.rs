// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Matching by terrain (`decisions/0016-by-terrain.md`): the optional
//! `by_terrain` member of `PaintStroke` and `FillTerrain`. The brush keeps
//! the variants of the terrain it paints, a variant row still places its
//! variant, fill and replace match every value of the start cell's
//! terrain, start cells with no terrain or a stray prototype match their
//! raw value, each combination with an erase, both refusals, preview and
//! dispatch, replay and undo.
use serde_json::{Value, json};
use std::{fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewLimits, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::brush::{Brush, BrushShape, MAXIMUM_STROKE_CELLS};
use tilewright_editor_ui::inspector;
use tilewright_editor_ui::tools::{ToolMode, ToolState};
use tilewright_editor_ui::{Action, Actor, RefusalCode, SelectionKey, Session};

const EAST: &str = "planes/main/layers/0/0_0.jsonc";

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
        Actor::new("editor:prototype").unwrap(),
    )
}
fn edit_json(root: &Path, path: &str, change: impl FnOnce(&mut Value)) {
    let path = root.join(path);
    let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut value);
    fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
}
/// The neutral fixture with the variant `grass_edge_15` (`v`) in terrain
/// `grass` and the variant `grass_edge_14` (`w`) in terrain `sand`, and the
/// floor of the 8 x 6 view:
///
/// ```text
///   x 01234567
/// y 0 ggggswsv
///   1 gvggssss
///   2 ggggstss
///   3 ggvgssss
///   4 ggggss.s
///   5 tgggssss
/// ```
///
/// `g` grass and `s` sand (each the first prototype of its terrain), `t`
/// stone (in no terrain), `.` no terrain. The catalog grants all five
/// values and erasing on `floor`, and `grass_edge_1` on `edge`. Then
/// `configure`.
fn fixture_with(configure: impl FnOnce(&Path)) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    copy_tree(&fixture_world("prototype-neutral"), root);
    edit_json(root, "profile/transitions.jsonc", |transitions| {
        transitions["terrains"][0]["protos"] = json!(["sand", "grass_edge_14"]);
        transitions["terrains"][1]["protos"] = json!(["grass", "grass_edge_15"]);
    });
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["editing"]["terrain"] = json!([
            {"grid": "floor", "values": ["grass", "sand", "grass_edge_15", "grass_edge_14", "stone"], "erase": true},
            {"grid": "edge", "values": ["grass_edge_1"]},
        ]);
    });
    edit_json(root, EAST, |chunk| {
        let floor = &mut chunk["terrain"]["floor"];
        floor["palette"] = json!({"g": "grass", "s": "sand", "v": "grass_edge_15", "w": "grass_edge_14", "t": "stone"});
        let rows = floor["rows"].as_array_mut().unwrap();
        for (row, text) in [
            "ggggswsv", "gvggssss", "ggggstss", "ggvgssss", "ggggss.s", "tgggssss",
        ]
        .into_iter()
        .enumerate()
        {
            rows[row] = json!(format!("{text:.<32}"));
        }
    });
    configure(root);
    let session = open(root);
    (dir, session)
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
fn floor(session: &Session, [x, y]: [i64; 2]) -> Option<String> {
    let chunk = session.history().document().world().planes()["main"]
        .chunks
        .get(&(0, x.div_euclid(32), y.div_euclid(32)))?;
    let local = usize::try_from(y.rem_euclid(32) * 32 + x.rem_euclid(32)).unwrap();
    chunk.ground.first()?.value(local).map(str::to_owned)
}
fn stroke_on(
    session: &Session,
    grid: &str,
    cells: &[[i64; 2]],
    proto: Option<&str>,
    by_terrain: bool,
) -> Action {
    Action::PaintStroke {
        plane: "main".into(),
        layer: 0,
        grid: grid.into(),
        cells: cells.to_vec(),
        proto: proto.map(str::to_owned),
        by_terrain,
        expected: revision(session),
    }
}
fn stroke(session: &Session, cells: &[[i64; 2]], proto: Option<&str>, by_terrain: bool) -> Action {
    stroke_on(session, "floor", cells, proto, by_terrain)
}
fn fill_on(
    session: &Session,
    grid: &str,
    at: [i64; 2],
    proto: Option<&str>,
    contiguous: bool,
    by_terrain: bool,
) -> Action {
    Action::FillTerrain {
        plane: "main".into(),
        layer: 0,
        grid: grid.into(),
        x: at[0],
        y: at[1],
        proto: proto.map(str::to_owned),
        contiguous,
        by_terrain,
        expected: revision(session),
    }
}
fn fill(
    session: &Session,
    at: [i64; 2],
    proto: Option<&str>,
    contiguous: bool,
    by_terrain: bool,
) -> Action {
    fill_on(session, "floor", at, proto, contiguous, by_terrain)
}
/// The sealed transaction a dry run of `action` prepares.
fn sealed(session: &mut Session, action: impl FnOnce(&Session) -> Action) -> String {
    let action = action(session);
    session
        .dry_run(action, |prepared| prepared.change.sealed().to_owned())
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
fn ats(sealed: &str) -> Vec<[i64; 2]> {
    operation_cells(sealed)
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
    let dry = session.dry_run(action.clone(), |_| ()).unwrap_err().code();
    let code = session
        .dispatch(action, &mut Records::default())
        .unwrap_err()
        .code();
    assert_eq!(dry, code, "a dry run refuses as a dispatch does");
    assert_eq!(revision(session), before, "a refusal changes nothing");
    code
}
/// The grass block of the view, x 0 to 3, every row.
fn grass_block() -> Vec<[i64; 2]> {
    (0..4).flat_map(|x| (0..6).map(move |y| [x, y])).collect()
}
/// The view's cells whose value is of terrain grass: the grass block but
/// the stone at (0, 5), and the variant at (7, 0).
fn grass_terrain(contiguous: bool) -> Vec<[i64; 2]> {
    let mut cells: Vec<[i64; 2]> = grass_block()
        .into_iter()
        .filter(|&cell| cell != [0, 5])
        .collect();
    if !contiguous {
        cells.push([7, 0]);
    }
    cells
}
const VARIANTS: [[i64; 2]; 2] = [[1, 1], [2, 3]];

#[test]
fn variants_survive_a_repaint_of_their_terrain() {
    let (_dir, mut session) = fixture();
    let cells = grass_block();
    // By raw value the brush overwrites both variants and the stone.
    let raw = sealed(&mut session, |s| stroke(s, &cells, Some("grass"), false));
    assert_eq!(ats(&raw), [[0, 5], [1, 1], [2, 3]]);
    // By terrain it leaves out every cell already of terrain grass: only
    // the stone, in no terrain, is painted.
    let kept = sealed(&mut session, |s| stroke(s, &cells, Some("grass"), true));
    assert_eq!(
        operation_cells(&kept),
        [json!({"at": [0, 5], "value": "grass", "expect": "stone"})]
    );
    // Another terrain is painted over grass and its variants alike.
    let sand = sealed(&mut session, |s| stroke(s, &cells, Some("sand"), true));
    assert_eq!(ats(&sand), cells);
    // A stroke over grass cells and variants only changes nothing.
    assert_eq!(
        refusal(&mut session, |s| stroke(s, &VARIANTS, Some("grass"), true)),
        RefusalCode::ChangeNone
    );
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    session
        .dispatch(
            stroke(&session, &cells, Some("grass"), true),
            &mut Records::default(),
        )
        .unwrap();
    for variant in VARIANTS {
        assert_eq!(floor(&session, variant).as_deref(), Some("grass_edge_15"));
    }
    assert_eq!(floor(&session, [0, 5]).as_deref(), Some("grass"));
}

#[test]
fn a_variant_row_still_places_its_variant() {
    let (_dir, mut session) = fixture();
    // Grass, the variant itself, grass and sand.
    let cells = [[0, 0], [1, 1], [2, 0], [4, 0]];
    for proto in [
        // A variant of grass: placed on grass, as by raw value.
        Some("grass_edge_15"),
        // A value in no terrain: the same.
        Some("stone"),
        // An erase: no skip rule applies (see the null test).
        None,
    ] {
        let raw = sealed(&mut session, |s| stroke(s, &cells, proto, false));
        let matched = sealed(&mut session, |s| stroke(s, &cells, proto, true));
        assert_eq!(matched, raw, "{proto:?}");
    }
    let placed = sealed(&mut session, |s| {
        stroke(s, &cells, Some("grass_edge_15"), true)
    });
    assert_eq!(ats(&placed), [[0, 0], [2, 0], [4, 0]]);
}

#[test]
fn fill_and_replace_by_terrain_close_the_holes_variants_leave() {
    let (_dir, mut session) = fixture();
    // Fill sand from grass: by raw value the variants are holes and the
    // fill stops at them; by terrain it covers them.
    let raw = sealed(&mut session, |s| fill(s, [0, 0], Some("sand"), true, false));
    let holes: Vec<[i64; 2]> = grass_terrain(true)
        .into_iter()
        .filter(|cell| !VARIANTS.contains(cell))
        .collect();
    assert_eq!(ats(&raw), holes);
    let matched = sealed(&mut session, |s| fill(s, [0, 0], Some("sand"), true, true));
    assert_eq!(ats(&matched), grass_terrain(true));
    // Started on a variant, by raw value it covers that cell alone; by
    // terrain the same region as from grass.
    let raw = sealed(&mut session, |s| fill(s, [1, 1], Some("sand"), true, false));
    assert_eq!(ats(&raw), [[1, 1]]);
    let matched_from_variant = sealed(&mut session, |s| fill(s, [1, 1], Some("sand"), true, true));
    assert_eq!(matched_from_variant, matched);
    // Replace reaches the variant at (7, 0), which no grass cell joins.
    let replaced = sealed(&mut session, |s| fill(s, [0, 0], Some("sand"), false, true));
    let mut terrain = grass_terrain(false);
    terrain.sort_unstable();
    assert_eq!(ats(&replaced), terrain);
    let raw_replaced = sealed(&mut session, |s| {
        fill(s, [0, 0], Some("sand"), false, false)
    });
    assert_eq!(ats(&raw_replaced), holes);
    // Replace grass by stone, from the variant at (7, 0).
    let stoned = sealed(&mut session, |s| {
        fill(s, [7, 0], Some("stone"), false, true)
    });
    assert_eq!(ats(&stoned), terrain);
    // Filling a terrain's region with its own first prototype keeps its
    // variants, as the brush does: by terrain it changes nothing, and the
    // refusal says why. By raw value the region is the raw grass cells,
    // which already hold grass.
    for contiguous in [true, false] {
        for start in [[0, 0], [1, 1]] {
            let error = session
                .dry_run(
                    fill(&session, start, Some("grass"), contiguous, true),
                    |_| (),
                )
                .unwrap_err();
            assert_eq!(error.code(), RefusalCode::ChangeNone);
            assert!(error.message().contains("matching by terrain"), "{error:?}");
            assert_eq!(
                session
                    .fill_changes(&fill(&session, start, Some("grass"), contiguous, true))
                    .unwrap_err()
                    .code(),
                RefusalCode::ChangeNone
            );
        }
    }
    assert_eq!(
        refusal(&mut session, |s| fill(
            s,
            [0, 0],
            Some("grass"),
            true,
            false
        )),
        RefusalCode::ChangeNone
    );
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    session
        .dispatch(
            fill(&session, [0, 0], Some("sand"), true, true),
            &mut Records::default(),
        )
        .unwrap();
    for cell in grass_terrain(true) {
        assert_eq!(floor(&session, cell).as_deref(), Some("sand"), "{cell:?}");
    }
    assert_eq!(floor(&session, [0, 5]).as_deref(), Some("stone"));
    assert_eq!(floor(&session, [7, 0]).as_deref(), Some("grass_edge_15"));
}

/// The view's cells of terrain sand: x 4 to 7, every row, but the grass
/// variant at (7, 0), the stone at (5, 2) and the empty (6, 4); the sand
/// variant at (5, 0) included.
fn sand_terrain() -> Vec<[i64; 2]> {
    (4..8)
        .flat_map(|x| (0..6).map(move |y| [x, y]))
        .filter(|cell| ![[7, 0], [5, 2], [6, 4]].contains(cell))
        .collect()
}

#[test]
fn filling_another_terrain_covers_its_variants_and_keeps_the_painted_one() {
    let (_dir, mut session) = fixture();
    // Fill grass from sand, by terrain: every sand cell, the sand variant
    // at (5, 0) included; by raw value the variant is a hole.
    for (start, contiguous) in [([4, 0], true), ([5, 0], true), ([4, 0], false)] {
        let action = fill(&session, start, Some("grass"), contiguous, true);
        let preview = session.fill_changes(&action).unwrap();
        let prepared = sealed(&mut session, |_| action);
        assert_eq!(ats(&prepared), preview, "{start:?}");
        assert_eq!(preview, sand_terrain(), "{start:?}");
        assert!(preview.contains(&[5, 0]));
    }
    let raw = sealed(&mut session, |s| {
        fill(s, [4, 0], Some("grass"), true, false)
    });
    let holes: Vec<[i64; 2]> = sand_terrain()
        .into_iter()
        .filter(|&cell| cell != [5, 0])
        .collect();
    assert_eq!(ats(&raw), holes);
    // A replace with grass from the stone, in no terrain, matches the stone
    // by its raw value and changes both stones.
    let stones = sealed(&mut session, |s| {
        fill(s, [5, 2], Some("grass"), false, true)
    });
    assert_eq!(ats(&stones), [[0, 5], [5, 2]]);
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    session
        .dispatch(
            fill(&session, [4, 0], Some("grass"), true, true),
            &mut Records::default(),
        )
        .unwrap();
    for cell in sand_terrain() {
        assert_eq!(floor(&session, cell).as_deref(), Some("grass"), "{cell:?}");
    }
    // The grass terrain's cells, its variants included, are left alone.
    for variant in VARIANTS.into_iter().chain([[7, 0]]) {
        assert_eq!(floor(&session, variant).as_deref(), Some("grass_edge_15"));
    }
    assert_eq!(floor(&session, [5, 2]).as_deref(), Some("stone"));
    // Now one grass region: a fill of grass by terrain changes nothing.
    assert_eq!(
        refusal(&mut session, |s| fill(s, [4, 0], Some("grass"), true, true)),
        RefusalCode::ChangeNone
    );
}

#[test]
fn start_cells_without_a_terrain_match_their_raw_value() {
    let (_dir, mut session) = fixture();
    for (at, proto, contiguous, cells) in [
        // No terrain: the empty cells joined to it, as by raw value.
        ([6, 4], Some("sand"), true, vec![[6, 4]]),
        ([6, 4], Some("grass"), false, vec![[6, 4]]),
        // A stray prototype in no terrain: its own raw value.
        ([5, 2], Some("sand"), true, vec![[5, 2]]),
        ([5, 2], Some("grass"), false, vec![[0, 5], [5, 2]]),
        ([0, 5], None, false, vec![[0, 5], [5, 2]]),
    ] {
        let raw = sealed(&mut session, |s| fill(s, at, proto, contiguous, false));
        let matched = sealed(&mut session, |s| fill(s, at, proto, contiguous, true));
        assert_eq!(matched, raw, "{at:?} {proto:?} {contiguous}");
        assert_eq!(ats(&matched), cells, "{at:?} {proto:?} {contiguous}");
    }
    // An erase from an empty start cell still changes nothing.
    assert_eq!(
        refusal(&mut session, |s| fill(s, [6, 4], None, true, true)),
        RefusalCode::ChangeNone
    );
}

#[test]
fn each_combination_with_an_erase() {
    let (_dir, mut session) = fixture();
    // Brush: no skip rule applies, so it erases exactly as without the
    // member, variants included.
    let cells = grass_block();
    let raw = sealed(&mut session, |s| stroke(s, &cells, None, false));
    let matched = sealed(&mut session, |s| stroke(s, &cells, None, true));
    assert_eq!(matched, raw);
    assert_eq!(ats(&matched), cells);
    // Fill: the whole terrain region joined to the start cell, variants
    // included; by raw value the variants stay.
    let filled = sealed(&mut session, |s| fill(s, [0, 0], None, true, true));
    let written = operation_cells(&filled);
    assert!(written.iter().all(|cell| cell["value"].is_null()));
    assert_eq!(ats(&filled), grass_terrain(true));
    assert_eq!(
        written
            .iter()
            .filter(|cell| cell["expect"] == "grass_edge_15")
            .count(),
        2
    );
    let raw_filled = sealed(&mut session, |s| fill(s, [0, 0], None, true, false));
    assert_eq!(ats(&raw_filled).len(), grass_terrain(true).len() - 2);
    // Replace: every cell of the terrain in the view.
    let replaced = sealed(&mut session, |s| fill(s, [1, 1], None, false, true));
    let mut terrain = grass_terrain(false);
    terrain.sort_unstable();
    assert_eq!(ats(&replaced), terrain);
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    session
        .dispatch(
            fill(&session, [1, 1], None, false, true),
            &mut Records::default(),
        )
        .unwrap();
    for cell in terrain {
        assert_eq!(floor(&session, cell), None, "{cell:?}");
    }
    assert_eq!(floor(&session, [0, 5]).as_deref(), Some("stone"));
    assert_eq!(floor(&session, [4, 0]).as_deref(), Some("sand"));
}

#[test]
fn by_terrain_needs_the_transitions_terrain_layer() {
    // A profile without transitions.
    let (_dir, mut session) = fixture_with(|root| {
        edit_json(root, "profile/profile.jsonc", |profile| {
            profile.as_object_mut().unwrap().remove("transitions");
        });
    });
    for action in [
        stroke(&session, &[[0, 0]], Some("sand"), true),
        stroke(&session, &[[0, 0]], None, true),
        fill(&session, [0, 0], Some("sand"), true, true),
        fill(&session, [0, 0], None, false, true),
        // Refused before the view and the grant.
        fill(&session, [40, 0], Some("sand"), true, true),
        stroke(&session, &[[0, 0]], Some("gate"), true),
    ] {
        assert_eq!(
            refusal(&mut session, |_| action.clone()),
            RefusalCode::InputInvalid,
            "{action:?}"
        );
    }
    assert_eq!(
        session
            .fill_changes(&fill(&session, [0, 0], Some("sand"), true, true))
            .unwrap_err()
            .code(),
        RefusalCode::InputInvalid
    );
    // A stroke checks its cells first: over the cap it is refused with
    // input.budget, before by_terrain.
    let over: Vec<[i64; 2]> = (0..=i64::try_from(MAXIMUM_STROKE_CELLS).unwrap())
        .map(|x| [x, 0])
        .collect();
    assert_eq!(
        refusal(&mut session, |s| stroke(s, &over, Some("sand"), true)),
        RefusalCode::InputBudget
    );
    // Without the member the same actions are prepared as before.
    sealed(&mut session, |s| stroke(s, &[[0, 0]], Some("sand"), false));
    sealed(&mut session, |s| fill(s, [0, 0], Some("sand"), true, false));

    // A grid that is not the terrain layer.
    let (_dir, mut session) = fixture();
    for action in [
        stroke_on(&session, "edge", &[[0, 0]], Some("grass_edge_1"), true),
        fill_on(&session, "edge", [0, 0], Some("grass_edge_1"), true, true),
        fill_on(&session, "edge", [0, 0], Some("grass_edge_1"), false, true),
        // A grid the profile does not have is not the terrain layer either.
        stroke_on(&session, "zone", &[[0, 0]], Some("grass"), true),
    ] {
        assert_eq!(
            refusal(&mut session, |_| action.clone()),
            RefusalCode::InputInvalid,
            "{action:?}"
        );
    }
    sealed(&mut session, |s| {
        stroke_on(s, "edge", &[[0, 0]], Some("grass_edge_1"), false)
    });
    sealed(&mut session, |s| {
        fill_on(s, "edge", [0, 0], Some("grass_edge_1"), true, false)
    });
}

#[test]
fn the_preview_and_the_dispatch_agree() {
    let (_dir, mut session) = fixture();
    // Fill and replace, by terrain, each rule, a value and an erase.
    for (at, proto, contiguous) in [
        ([0, 0], Some("sand"), true),
        ([1, 1], Some("sand"), false),
        ([7, 0], None, false),
        ([5, 2], Some("grass"), false),
        ([4, 0], Some("grass"), true),
        ([5, 0], Some("stone"), false),
    ] {
        let action = fill(&session, at, proto, contiguous, true);
        let preview = session.fill_changes(&action).unwrap();
        assert_eq!(preview, ats(&sealed(&mut session, |_| action)), "{at:?}");
    }
    // A brush stroke begun as a native press does, matched by terrain.
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Terrain);
    tools
        .choose_terrain(session.catalog(), "floor", "grass")
        .unwrap();
    tools.set_brush(Brush {
        shape: BrushShape::Square,
        radius: 1,
    });
    let key = |x, y| SelectionKey::Cell {
        plane: "main".into(),
        layer: 0,
        grid: "floor".into(),
        x,
        y,
    };
    session
        .dispatch(
            Action::Select {
                generation: session.generation(),
                key: key(1, 1),
            },
            &mut Records::default(),
        )
        .unwrap();
    let selected = session.selection().unwrap().clone();
    let inspected = inspector::inspect(
        session.world(),
        session.catalog(),
        session.selection(),
        session.generation(),
        revision(&session),
    );
    tools
        .begin_stroke(&inspected, &selected, !session.can_prepare())
        .unwrap();
    tools
        .extend_stroke(&key(1, 4), session.generation())
        .unwrap();
    let mut running = tools.stroke().unwrap().clone();
    assert!(
        running.by_terrain(),
        "the desktop's Match by terrain is on by default on the terrain layer"
    );
    let cells: Vec<[i64; 2]> = running.cells().collect();
    assert_eq!(cells.len(), 18);
    running.set_by_terrain(false);
    let raw = session.stroke_changes(&running).unwrap();
    assert_eq!(raw, [[0, 5], [1, 1], [2, 3]]);
    running.set_by_terrain(true);
    let preview = session.stroke_changes(&running).unwrap();
    assert_eq!(preview, [[0, 5]]);
    let prepared = sealed(&mut session, |s| stroke(s, &cells, Some("grass"), true));
    assert_eq!(ats(&prepared), preview);
    // Without the member the preview is the raw stroke again.
    running.set_by_terrain(false);
    assert_eq!(session.stroke_changes(&running).unwrap(), raw);
}

#[cfg(target_os = "linux")]
#[test]
fn a_recorded_step_replays_byte_for_byte_and_undo_restores_it() {
    let (dir, mut session) = fixture();
    let chunk = dir.path().join(EAST);
    let original = fs::read(&chunk).unwrap();
    let mut records = Records::default();
    for action in [
        stroke(&session, &grass_block(), Some("grass"), true),
        stroke(&session, &grass_block(), None, true),
        fill(&session, [0, 0], Some("sand"), true, true),
        fill(&session, [1, 1], Some("stone"), false, true),
        fill(&session, [0, 0], None, true, true),
        fill(&session, [7, 0], None, false, true),
    ] {
        session.dispatch(action.clone(), &mut records).unwrap();
        let step = session.applied_steps().last().unwrap();
        let (published, recorded) = (
            step.transaction.to_owned(),
            step.origin.unwrap().action().clone(),
        );
        // The step records the member as it was dispatched.
        assert_eq!(recorded, action);
        let changed = fs::read(&chunk).unwrap();
        assert_ne!(changed, original);
        // One undo restores every cell exactly.
        session.dispatch(Action::Undo, &mut records).unwrap();
        assert_eq!(fs::read(&chunk).unwrap(), original);
        // The recorded action, prepared again on the same World, is the
        // same transaction byte for byte, in this session and another.
        assert_eq!(sealed(&mut session, |_| recorded.clone()), published);
        let mut other = open(dir.path());
        assert_eq!(sealed(&mut other, |_| recorded), published);
        // Redo writes the same bytes.
        session.dispatch(Action::Redo, &mut records).unwrap();
        assert_eq!(fs::read(&chunk).unwrap(), changed);
        session.dispatch(Action::Undo, &mut records).unwrap();
        assert_eq!(fs::read(&chunk).unwrap(), original);
    }
}
