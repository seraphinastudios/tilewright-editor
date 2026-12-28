// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Object scatter (ADR 0026): the rule, its golden vectors, and the edit
//! that places the objects. The world is a temporary copy of the MIT
//! neutral sample with a view of 64 x 64 grass tiles, a sand river across
//! them and no objects; its `marker` has the variants `new` and `old`.
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{
    ObjectScatter, PreviewLimits, ScatterEntry, ScatterGround, SelectionKey, loader,
};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::{
    Action, RefusalCode, Session,
    brush::{Brush, BrushShape},
    scatter_objects::{MAXIMUM_SCATTERED_OBJECTS, ScatterPlan},
    tools::{SCATTER_DENSITIES, ToolMode, ToolState},
    uid::SeededUidSource,
};
use tilewright_source::VariantChoice;

const SIDE: i64 = 64;
/// The river's columns.
const RIVER: std::ops::Range<i64> = 10..13;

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
#[derive(Default)]
struct Records(Vec<String>);
impl RecoveryStore for Records {
    fn retain(&mut self, inverse: &str) -> Result<(), String> {
        self.0.push(inverse.into());
        Ok(())
    }
}
/// Chunk `[cx, cy]` of grass, with the river and `objects`.
fn chunk([cx, cy]: [i64; 2], objects: &[Value]) -> Value {
    let row: String = (0..32)
        .map(|x| {
            if RIVER.contains(&(cx * 32 + x)) {
                's'
            } else {
                'g'
            }
        })
        .collect();
    json!({"format": "tilewright.chunk/1", "plane": "main", "layer": 0, "chunk": [cx, cy],
        "terrain": {"floor": {"palette": {"g": "grass", "s": "sand"}, "rows": vec![row; 32]}},
        "objects": objects})
}
/// An object of `proto` on plane tile `at`, and its chunk.
fn standing(uid: &str, proto: &str, at: [i64; 2]) -> ([i64; 2], Value) {
    let [x, y] = at;
    (
        [x.div_euclid(32), y.div_euclid(32)],
        json!({"uid": uid, "at": [x.rem_euclid(32), y.rem_euclid(32)], "proto": proto, "layer": "item"}),
    )
}
/// The world with `objects` standing in it and its catalog changed by
/// `catalog`.
fn meadow(
    objects: &[([i64; 2], Value)],
    catalog: impl FnOnce(&mut Value),
) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    copy_tree(&fixture_world("prototype-neutral"), root);
    fs::remove_dir_all(root.join("planes/main/layers")).unwrap();
    fs::create_dir_all(root.join("planes/main/layers/0")).unwrap();
    fs::remove_file(root.join("planes/main/anchors.jsonc")).unwrap();
    // One column of chunks more than the view, to its right.
    for cx in 0..3 {
        for cy in 0..2 {
            let here: Vec<Value> = objects
                .iter()
                .filter(|(chunk, _)| *chunk == [cx, cy])
                .map(|(_, object)| object.clone())
                .collect();
            fs::write(
                root.join(format!("planes/main/layers/0/{cx}_{cy}.jsonc")),
                serde_json::to_vec_pretty(&chunk([cx, cy], &here)).unwrap(),
            )
            .unwrap();
        }
    }
    edit_json(root, "defs/proto/marker.jsonc", |definition| {
        definition["variants"] = json!({"new": {}, "old": {}});
        definition["mixes"] = json!({"default": {"seed": 1, "of": [
            {"variant": "new", "weight": 1}, {"variant": "old", "weight": 1}]}});
    });
    edit_json(root, "preview.jsonc", |value| {
        value["view"]["bounds"] = json!([0, 0, SIDE, SIDE]);
        value["editing"]["movable_uids"] = json!([]);
        value["editing"]["fields"] = json!([]);
        catalog(value);
    });
    let document = WorldDocument::open(root).unwrap();
    let (catalog, resources) = loader::load(
        document.source(),
        document.world(),
        PreviewLimits::default(),
    )
    .unwrap();
    let mut session = Session::new(
        History::new(document),
        catalog,
        resources,
        tilewright_editor_ui::Actor::new("editor:prototype").unwrap(),
    );
    session.set_uid_source(Box::new(SeededUidSource::new(42)));
    (dir, session)
}
fn square(from: i64, to: i64) -> Vec<[i64; 2]> {
    (from..to)
        .flat_map(|x| (from..to).map(move |y| [x, y]))
        .collect()
}
fn entry(proto: &str, weight: u32) -> ScatterEntry {
    ScatterEntry {
        proto: proto.into(),
        look: None,
        weight,
    }
}
fn scatter(entries: Vec<ScatterEntry>, density: u16, distance: u16) -> ObjectScatter {
    ObjectScatter {
        entries,
        density,
        distance,
        ground: None,
    }
}
fn action(session: &Session, cells: &[[i64; 2]], scatter: &ObjectScatter, seed: u32) -> Action {
    Action::ScatterObjects {
        plane: "main".into(),
        layer: 0,
        cells: cells.to_vec(),
        scatter: scatter.clone(),
        seed,
        expected: session.history().document().revision(),
    }
}
fn plan(
    session: &Session,
    cells: &[[i64; 2]],
    scatter: &ObjectScatter,
    seed: u32,
) -> Result<ScatterPlan, (RefusalCode, String)> {
    let revision = session.history().document().revision();
    session
        .scatter_objects_plan("main", 0, cells, scatter, seed, revision)
        .map_err(|error| (error.code(), error.message().to_owned()))
}
fn placed(plan: &ScatterPlan) -> Vec<(i64, i64, usize)> {
    plan.objects
        .iter()
        .map(|object| (object.at[0], object.at[1], object.entry))
        .collect()
}
fn squared([ax, ay]: [i64; 2], [bx, by]: [i64; 2]) -> i64 {
    (ax - bx).pow(2) + (ay - by).pow(2)
}

/// From an independent implementation of the rule (a short script outside
/// this repository, written from the module text).
#[test]
fn the_rule_matches_its_golden_vectors() {
    let (_dir, session) = meadow(&[], |_| {});
    let cells = square(24, 40);
    let two = |a, b| vec![entry("marker", a), entry("stone", b)];
    let found = plan(&session, &cells, &scatter(two(3, 1), 300, 3), 7).unwrap();
    assert_eq!(
        placed(&found),
        [
            (24, 32, 0),
            (25, 26, 0),
            (26, 38, 1),
            (28, 34, 1),
            (32, 25, 0),
            (32, 29, 0),
            (33, 35, 0),
            (33, 39, 0),
            (37, 32, 0),
            (37, 36, 0),
            (39, 24, 0),
            (39, 27, 0),
            (39, 39, 0),
        ]
    );
    assert_eq!((found.blocked, found.near), (0, 64 - 13));
    let found = plan(&session, &cells, &scatter(two(1, 1), 1000, 2), u32::MAX).unwrap();
    assert_eq!(found.objects.len(), 32);
    assert_eq!(
        placed(&found)[..5],
        [
            (24, 32, 0),
            (24, 34, 0),
            (24, 39, 1),
            (25, 28, 1),
            (26, 34, 1)
        ]
    );
}

/// As above, from the same rule: spatial layer 2, tiles below 0, wide
/// objects and ground on either grid.
#[test]
fn the_golden_vectors_hold_for_wide_objects_layers_and_every_ground_grid() {
    let (dir, session) = meadow(&[], |catalog| {
        catalog["view"]["layer"] = json!(2);
        catalog["view"]["bounds"] = json!([-SIDE, -SIDE, SIDE, SIDE]);
        for entry in catalog["prototypes"].as_array_mut().unwrap() {
            if entry["proto"] == "crate" {
                entry["footprint"] = json!([40, 3]);
            }
        }
    });
    drop(session);
    // The first crate's end is four tiles into the view, from the second
    // chunk to its left.
    let objects = [
        standing("crate_1", "crate", [-100, -20]),
        standing("crate_2", "crate", [-10, -12]),
        standing("bush_1", "bush", [-40, -31]),
    ];
    // Of a chunk's rows, 0 to 3 hold ground on the second grid only and 4 to
    // 7 none at all.
    let rows = |grass: &dyn Fn(usize) -> bool| -> Vec<String> {
        (0..32)
            .map(|y| if grass(y) { "g" } else { "." }.repeat(32))
            .collect()
    };
    let ground = |rows| json!({"palette": {"g": "grass"}, "rows": rows});
    fs::create_dir_all(dir.path().join("planes/main/layers/2")).unwrap();
    for cx in -4..2 {
        for cy in -2..1 {
            let here: Vec<&Value> = objects
                .iter()
                .filter(|(chunk, _)| *chunk == [cx, cy])
                .map(|(_, object)| object)
                .collect();
            let chunk = json!({"format": "tilewright.chunk/1", "plane": "main", "layer": 2,
                "chunk": [cx, cy], "objects": here,
                "terrain": {"floor": ground(rows(&|y| y >= 8)), "edge": ground(rows(&|y| y < 4))}});
            let path = format!("planes/main/layers/2/{cx}_{cy}.jsonc");
            fs::write(dir.path().join(path), chunk.to_string()).unwrap();
        }
    }
    let document = WorldDocument::open(dir.path()).unwrap();
    let (catalog, _) = loader::load(
        document.source(),
        document.world(),
        PreviewLimits::default(),
    )
    .unwrap();
    let cells: Vec<[i64; 2]> = (-SIDE..0)
        .flat_map(|x| (-32..0).map(move |y| [x, y]))
        .collect();
    let found = tilewright_editor_ui::scatter_objects::plan(
        document.world(),
        &catalog,
        "main",
        2,
        &cells,
        &scatter(vec![entry("crate", 1), entry("stone", 1)], 60, 4),
        3,
    )
    .unwrap();
    assert_eq!(
        placed(&found),
        [
            (-54, -18, 1),
            (-52, -32, 1),
            (-51, -14, 1),
            (-51, -3, 1),
            (-50, -10, 1),
            (-44, -11, 1),
            (-36, -8, 1),
            (-30, -18, 0),
            (-28, -29, 1),
            (-19, -30, 1),
            (-17, -11, 1),
            (-13, -7, 1),
            (-7, -1, 1),
            (-4, -32, 1),
        ]
    );
    assert_eq!((found.blocked, found.near), (35, 74));
}

#[test]
fn density_weights_and_distance_hold_over_a_large_stroke() {
    let (_dir, session) = meadow(&[], |_| {});
    let cells = square(0, SIDE);
    let settings = scatter(vec![entry("marker", 3), entry("stone", 1)], 200, 1);
    let found = plan(&session, &cells, &settings, 1).unwrap();
    // A fifth of 4,096 tiles, three markers to a stone.
    assert!(
        (740..900).contains(&found.objects.len()),
        "{}",
        found.objects.len()
    );
    let stones = found
        .objects
        .iter()
        .filter(|object| object.entry == 1)
        .count();
    assert!((found.objects.len() / 5..found.objects.len() / 3).contains(&stones));
    for distance in [2_u16, 3, 5, 16] {
        let found = plan(
            &session,
            &cells,
            &ObjectScatter {
                distance,
                ..settings.clone()
            },
            1,
        )
        .unwrap();
        for (index, a) in found.objects.iter().enumerate() {
            for b in &found.objects[index + 1..] {
                assert!(
                    squared(a.at, b.at) >= i64::from(distance).pow(2),
                    "{a:?} {b:?}"
                );
            }
        }
    }
    // Another seed, another pattern.
    assert_ne!(
        plan(&session, &cells, &settings, 2).unwrap().objects,
        found.objects
    );
}

#[test]
fn blocked_tiles_stay_free() {
    let everywhere = scatter(vec![entry("stone", 1)], 1000, 1);
    let objects = [
        standing("crate_1", "crate", [3, 3]),
        standing("crate_2", "crate", [20, 20]),
    ];
    // The crate covers 2 x 3 tiles.
    let (_dir, session) = meadow(&objects, |catalog| {
        for entry in catalog["prototypes"].as_array_mut().unwrap() {
            if entry["proto"] == "crate" {
                entry["footprint"] = json!([2, 3]);
            }
        }
    });
    let cells = square(0, 10);
    let found = plan(&session, &cells, &everywhere, 5).unwrap();
    let tiles: BTreeSet<[i64; 2]> = found.objects.iter().map(|object| object.at).collect();
    let covered: BTreeSet<[i64; 2]> = [[3, 3], [3, 4], [3, 5], [4, 3], [4, 4], [4, 5]].into();
    let all: BTreeSet<[i64; 2]> = cells.iter().copied().collect();
    assert_eq!(tiles, &all - &covered);
    assert_eq!((found.blocked, found.near), (6, 0));

    // Only on grass: the river stays free.
    let mut grass = everywhere.clone();
    grass.ground = Some(ScatterGround {
        grid: "floor".into(),
        values: vec!["grass".into()],
    });
    let cells: Vec<[i64; 2]> = (8..16).flat_map(|x| (8..12).map(move |y| [x, y])).collect();
    let found = plan(&session, &cells, &grass, 5).unwrap();
    assert_eq!(found.objects.len(), 5 * 4);
    assert!(
        !found
            .objects
            .iter()
            .any(|object| RIVER.contains(&object.at[0]))
    );
    assert_eq!(found.blocked, 3 * 4);

    // A wide object needs ground and room under all of it.
    let mut wide = scatter(vec![entry("crate", 1)], 1000, 1);
    wide.ground.clone_from(&grass.ground);
    let found = plan(&session, &cells, &wide, 5).unwrap();
    for (index, a) in found.objects.iter().enumerate() {
        assert!(!RIVER.contains(&(a.at[0] + 1)), "{a:?}");
        for b in &found.objects[index + 1..] {
            let apart = (a.at[0] - b.at[0]).abs() >= 2 || (a.at[1] - b.at[1]).abs() >= 3;
            assert!(apart, "{a:?} {b:?}");
        }
    }
}

#[test]
fn a_tile_without_ground_stays_free() {
    let (dir, session) = meadow(&[], |_| {});
    drop(session);
    edit_json(dir.path(), "planes/main/layers/0/0_0.jsonc", |chunk| {
        chunk["terrain"]["floor"]["rows"][2] = json!(".".repeat(32));
    });
    let document = WorldDocument::open(dir.path()).unwrap();
    let (catalog, _) = loader::load(
        document.source(),
        document.world(),
        PreviewLimits::default(),
    )
    .unwrap();
    let found = tilewright_editor_ui::scatter_objects::plan(
        document.world(),
        &catalog,
        "main",
        0,
        &square(0, 5),
        &scatter(vec![entry("stone", 1)], 1000, 1),
        1,
    )
    .unwrap();
    assert_eq!((found.objects.len(), found.blocked), (20, 5));
    assert!(found.objects.iter().all(|object| object.at[1] != 2));
}

#[test]
fn it_keeps_its_distance_from_its_own_kinds_also_outside_the_view() {
    let objects = [
        standing("stone_in", "stone", [40, 40]),
        // Two tiles past the view's right edge.
        standing("stone_out", "stone", [SIDE + 1, 20]),
        standing("bush_1", "bush", [50, 50]),
    ];
    let (_dir, session) = meadow(&objects, |_| {});
    let cells = square(0, SIDE);
    let settings = scatter(vec![entry("stone", 1)], 300, 4);
    let mut nearest = i64::MAX;
    for seed in 0..40 {
        let found = plan(&session, &cells, &settings, seed).unwrap();
        for object in &found.objects {
            assert!(squared(object.at, [40, 40]) >= 16, "{object:?}");
            assert!(squared(object.at, [SIDE + 1, 20]) >= 16, "{object:?}");
            assert_ne!(object.at, [50, 50]);
            nearest = nearest.min(squared(object.at, [50, 50]));
        }
    }
    // Another kind only keeps its own tile.
    assert!(nearest < 16);
}

#[test]
fn a_stroke_is_one_step_with_new_uids_and_the_entries_looks() {
    // Publication is checked on Linux only; other platforms refuse it.
    if !cfg!(target_os = "linux") {
        return;
    }
    let (dir, mut session) = meadow(&[], |_| {});
    let path = dir.path().join("planes/main/layers/0/0_0.jsonc");
    let before = fs::read(&path).unwrap();
    let mut settings = scatter(vec![entry("marker", 1), entry("stone", 1)], 400, 2);
    settings.entries[0].look = Some(VariantChoice::Variant("old".into()));
    let cells = square(14, 30);
    let edit = action(&session, &cells, &settings, 9);
    let found = plan(&session, &cells, &settings, 9).unwrap();
    // The same stroke with the same seed prepares the same objects.
    let sealed = |session: &mut Session| {
        session
            .dry_run(edit.clone(), |prepared| {
                let sealed: Value = serde_json::from_str(prepared.change.sealed()).unwrap();
                let operations = sealed["operations"].as_array().unwrap().clone();
                operations
                    .iter()
                    .map(|operation| {
                        (
                            operation["at"].clone(),
                            operation["object"]["proto"].clone(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap()
    };
    assert_eq!(sealed(&mut session), sealed(&mut session));
    let mut records = Records::default();
    session.dispatch(edit, &mut records).unwrap();
    assert_eq!(session.history().depths(), (1, 0));
    assert_eq!(records.0.len(), 1);
    let note = &session.notes()[0];
    assert!(
        note.starts_with(&format!(
            "Scatters {} objects over 256 tiles: ",
            found.objects.len()
        )),
        "{note}"
    );
    let step = session.applied_steps().last().unwrap();
    let uids = step.origin.unwrap().placed_objects().to_vec();
    assert_eq!(uids.len(), found.objects.len());
    for (uid, expected) in uids.iter().zip(&found.objects) {
        let object = session.world().object(uid).unwrap();
        let [x, y] = expected.at;
        assert_eq!(
            object.at.map(|[lx, ly]| [i64::from(lx), i64::from(ly)]),
            Some([x, y])
        );
        let entry = &settings.entries[expected.entry];
        assert_eq!(
            (&object.proto, &object.variant),
            (&entry.proto, &entry.look)
        );
    }
    // The same stroke again only fills gaps, at the same distance.
    let again = plan(&session, &cells, &settings, 9).unwrap();
    assert!(again.objects.len() < found.objects.len() / 2);
    for new in &again.objects {
        assert!(found.objects.iter().all(|old| squared(new.at, old.at) >= 4));
    }
    session.dispatch(Action::Undo, &mut records).unwrap();
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn more_objects_than_one_step_takes_refuse_the_whole_stroke() {
    let (_dir, session) = meadow(&[], |_| {});
    let everywhere = scatter(vec![entry("stone", 1)], 1000, 1);
    let mut cells = square(16, 48);
    assert_eq!(cells.len(), MAXIMUM_SCATTERED_OBJECTS);
    let found = plan(&session, &cells, &everywhere, 1).unwrap();
    assert_eq!(found.objects.len(), MAXIMUM_SCATTERED_OBJECTS);
    cells.push([48, 0]);
    let (code, message) = plan(&session, &cells, &everywhere, 1).unwrap_err();
    assert_eq!(code, RefusalCode::InputBudget);
    assert!(message.contains("1025 objects"), "{message}");
}

#[test]
fn every_refusal_names_its_reason() {
    use RefusalCode::{
        ChangeNone, GrantMissing, InputBudget, InputInvalid, ScopeOutsideView, TargetUnknown,
    };
    let (_dir, session) = meadow(&[], |_| {});
    let good = scatter(vec![entry("stone", 1)], 1000, 1);
    let cells = square(0, 2);
    let ground = |grid: &str, values: &[&str]| {
        Some(ScatterGround {
            grid: grid.into(),
            values: values.iter().map(|value| (*value).to_owned()).collect(),
        })
    };
    let changed = |change: &dyn Fn(&mut ObjectScatter)| {
        let mut settings = good.clone();
        change(&mut settings);
        settings
    };
    for (settings, code) in [
        (changed(&|s| s.entries.clear()), InputInvalid),
        (
            changed(&|s| s.entries = vec![entry("stone", 1); 33]),
            InputBudget,
        ),
        (changed(&|s| s.entries[0].weight = 0), InputInvalid),
        (changed(&|s| s.entries[0].weight = 10_001), InputInvalid),
        (changed(&|s| s.density = 0), InputInvalid),
        (changed(&|s| s.density = 1001), InputInvalid),
        (changed(&|s| s.distance = 0), InputInvalid),
        (changed(&|s| s.distance = 17), InputInvalid),
        (changed(&|s| s.ground = ground("floor", &[])), InputInvalid),
        (
            changed(&|s| s.ground = ground("floor", &["sand", "grass"])),
            InputInvalid,
        ),
        (
            changed(&|s| s.ground = ground("ceiling", &["grass"])),
            TargetUnknown,
        ),
        (
            changed(&|s| s.entries[0].proto = "sand".into()),
            GrantMissing,
        ),
        // Stone has no variants.
        (
            changed(&|s| s.entries[0].look = Some(VariantChoice::Mix("default".into()))),
            InputInvalid,
        ),
        (
            changed(&|s| s.ground = ground("floor", &["sand"])),
            ChangeNone,
        ),
    ] {
        let refused = plan(&session, &cells, &settings, 1).unwrap_err();
        assert_eq!(refused.0, code, "{settings:?}: {}", refused.1);
    }
    for (cells, code) in [
        (vec![], InputBudget),
        (vec![[1, 0], [0, 0]], InputInvalid),
        (vec![[0, 0], [SIDE, 0]], ScopeOutsideView),
    ] {
        assert_eq!(plan(&session, &cells, &good, 1).unwrap_err().0, code);
    }
}

fn cell(x: i64, y: i64) -> SelectionKey {
    SelectionKey::Cell {
        plane: "main".into(),
        layer: 0,
        grid: "floor".into(),
        x,
        y,
    }
}

#[test]
fn the_brush_records_what_was_chosen_at_the_press() {
    let (_dir, session) = meadow(&[], |catalog| {
        catalog["editing"]["scatters"] = json!([{"name": "field",
            "entries": [{"proto": "stone", "weight": 2}, {"proto": "bush", "weight": 1}],
            "density": 70, "distance": 3, "ground": {"grid": "floor", "values": ["grass"]}}]);
    });
    let catalog = session.catalog();
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Place);
    assert!(tools.choose_object_scatter(catalog, None).is_err());
    assert!(tools.choose_object_scatter(catalog, Some("wood")).is_err());
    tools.choose_placement(catalog, "marker").unwrap();
    tools
        .choose_look(session.world(), Some(VariantChoice::Variant("old".into())))
        .unwrap();
    tools.choose_object_scatter(catalog, None).unwrap();
    // The chosen look stays, and a click no longer places.
    let own = tools.scatter_settings(catalog).unwrap();
    assert_eq!(own.entries.len(), 1);
    assert_eq!(own.entries[0].proto, "marker");
    assert_eq!(
        own.entries[0].look,
        Some(VariantChoice::Variant("old".into()))
    );
    let expected = session.history().document().revision();
    assert!(
        tools
            .place_action(catalog, &cell(1, 1), expected, false)
            .is_err()
    );
    // The catalog scatter brings its own settings, which the steps change.
    tools.choose_object_scatter(catalog, Some("field")).unwrap();
    assert!(tools.look_choice(session.world()).is_none());
    let preset = tools.scatter_settings(catalog).unwrap();
    assert_eq!(preset, catalog.editing().scatters["field"]);
    tools.step_scatter_density(true);
    tools.step_scatter_distance(false);
    let settings = tools.scatter_settings(catalog).unwrap();
    assert_eq!((settings.density, settings.distance), (100, 2));
    for _ in 0..20 {
        tools.step_scatter_density(false);
        tools.step_scatter_distance(false);
    }
    let lowest = tools.scatter_settings(catalog).unwrap();
    assert_eq!((lowest.density, lowest.distance), (SCATTER_DENSITIES[0], 1));
    for _ in 0..20 {
        tools.step_scatter_density(true);
        tools.step_scatter_distance(true);
    }
    let highest = tools.scatter_settings(catalog).unwrap();
    assert_eq!((highest.density, highest.distance), (1000, 16));

    tools.set_brush(Brush {
        shape: BrushShape::Square,
        radius: 1,
    });
    tools
        .begin_scatter_brush(catalog, &cell(5, 5), 77, expected, 3, false)
        .unwrap();
    assert!(tools.stroking());
    tools.extend_stroke(&cell(7, 5), 3).unwrap();
    // A step during the drag waits for the next one.
    tools.step_scatter_distance(false);
    let Some(Action::ScatterObjects {
        cells,
        scatter,
        seed,
        ..
    }) = tools.finish_stroke(3, false).unwrap()
    else {
        panic!("not one scatter");
    };
    assert_eq!((cells.len(), seed), (15, 77));
    assert_eq!(scatter, highest);
    assert!(!tools.stroking());
    // A changed frame ends the gesture; so do Esc and another choice.
    tools
        .begin_scatter_brush(catalog, &cell(5, 5), 77, expected, 3, false)
        .unwrap();
    assert!(tools.extend_stroke(&cell(6, 5), 4).is_err());
    assert!(!tools.stroking());
    for choose in [
        |tools: &mut ToolState, session: &Session| {
            tools.choose_placement(session.catalog(), "marker")
        },
        |tools: &mut ToolState, session: &Session| tools.choose_erase_objects(session.catalog()),
    ] {
        tools.choose_object_scatter(catalog, Some("field")).unwrap();
        choose(&mut tools, &session).unwrap();
        assert!(tools.object_scatter().is_none());
    }
}

/// What the largest scatter costs: `cargo test -p tilewright-editor-ui
/// --test scatter_objects measure -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn measure_the_largest_scatter() {
    let (_dir, mut session) = meadow(&[], |_| {});
    let everywhere = scatter(vec![entry("marker", 1)], 1000, 1);
    let cells = square(16, 48);
    let edit = action(&session, &cells, &everywhere, 1);
    let start = std::time::Instant::now();
    session.dispatch(edit, &mut Records::default()).unwrap();
    println!("1,024 objects: {:?}", start.elapsed());
    for (density, distance) in [(200, 2), (1000, 2), (1000, 16)] {
        let settings = scatter(vec![entry("stone", 1)], density, distance);
        let start = std::time::Instant::now();
        let found = plan(&session, &square(0, SIDE), &settings, 1);
        println!(
            "plan of 4,096 tiles, density {density}, distance {distance}: {:?}, {} objects",
            start.elapsed(),
            found.map_or(0, |found| found.objects.len())
        );
    }
}
