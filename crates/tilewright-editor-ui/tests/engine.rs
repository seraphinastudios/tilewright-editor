// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The engine boundary that every front end relies on: the actor reaches
//! every transaction, every edit is addressed without the frame selection
//! and publishes in its dispatch, and every refusal carries its code.
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{ObjectScatter, PreviewLimits, ScatterEntry, SelectionKey, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::stack_order::StackMove;
use tilewright_editor_ui::stamp::StampObject;
use tilewright_editor_ui::uid::SeededUidSource;
use tilewright_editor_ui::{Action, Actor, PortalTarget, RefusalCode, Session, SessionPhase};
use tilewright_source::VariantChoice;

const CHUNK: &str = "planes/main/layers/0/0_0.jsonc";
/// The desktop app's actor.
const APP_ACTOR: &str = "editor:prototype";
/// Another actor, with characters JSON must escape.
const AGENT_ACTOR: &str = "agent:engine \"test\" \\ suite";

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
    let mut session = Session::new(
        History::new(document),
        catalog,
        resources,
        Actor::new(actor).unwrap(),
    );
    session.set_uid_source(Box::new(SeededUidSource::new(7)));
    session
}
fn fixture_with(configure: impl FnOnce(&Path)) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    // One scatter palette, a height range and one raised tile (5, 5) to
    // smooth, and two bushes with two variants on tile (7, 5), so every edit
    // kind can be prepared.
    edit_json(dir.path(), "defs/proto/bush.jsonc", |definition| {
        definition["variants"] = json!({"round": {}, "wild": {}});
        definition["mixes"] = json!({"default": {"seed": 1, "of": [
            {"variant": "round", "weight": 1}, {"variant": "wild", "weight": 1}]}});
    });
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        catalog["editing"]["palettes"] = json!([{"name": "speckle", "grid": "floor",
            "entries": [{"value": "grass", "weight": 3}, {"value": "sand", "weight": 1}]}]);
        catalog["editing"]["heights"] = json!({"min": -16, "max": 16});
        catalog["editing"]["road_styles"] = json!([{"name": "cobble", "grid": "floor",
            "center": {"value": "sand"}, "radius": 0,
            "bank": {"palette": "speckle", "width": 1}, "heights": "grade"}]);
    });
    edit_json(dir.path(), "planes/main/layers/0/0_0.jsonc", |chunk| {
        let mut rows = vec![vec![0; 32]; 32];
        rows[5][5] = 8;
        chunk["terrain"]["height"] = json!({ "rows": rows });
        // Two objects on one tile, to reorder.
        for uid in ["hedge_1", "hedge_2"] {
            chunk["objects"]
                .as_array_mut()
                .unwrap()
                .push(json!({"uid": uid, "at": [7, 5], "proto": "bush", "layer": "item"}));
        }
    });
    configure(dir.path());
    dir
}
/// Parse, change and rewrite a JSON file.
fn edit_json(root: &Path, path: &str, change: impl FnOnce(&mut Value)) {
    let path = root.join(path);
    let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut value);
    fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
}
/// The neutral fixture with one unused zone, `spare`, to delete.
fn spare_zone(root: &Path) {
    edit_json(root, "planes/main/zones.jsonc", |zones| {
        zones["zones"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "spare"}));
    });
}
#[derive(Default)]
struct Records {
    fail: bool,
    inverses: Vec<String>,
}
impl RecoveryStore for Records {
    fn retain(&mut self, inverse: &str) -> Result<(), String> {
        if self.fail {
            return Err("injected durable retention failure".into());
        }
        self.inverses.push(inverse.into());
        Ok(())
    }
}
fn revision(session: &Session) -> [u8; 32] {
    session.history().document().revision()
}
/// The sealed transaction the session prepares for `action`, which it
/// does not publish.
fn sealed(session: &mut Session, action: Action) -> String {
    session
        .dry_run(action, |prepared| prepared.change.sealed().to_owned())
        .unwrap_or_else(|error| panic!("{} {error}", error.code()))
}
fn actor_of(sealed: &str) -> String {
    let sealed: Value = serde_json::from_str(sealed).unwrap();
    sealed["actor"].as_str().unwrap().to_owned()
}

/// The name of every edit `Action`; `None` for selection and history
/// actions. The match has no wildcard, so a new variant does not
/// compile until it is classified here, and an edit must then join
/// [`EDIT_KINDS`] and [`edits`].
fn edit_kind(action: &Action) -> Option<&'static str> {
    match action {
        Action::Move { .. } => Some("Move"),
        Action::SetField { .. } => Some("SetField"),
        Action::Paint { .. } => Some("Paint"),
        Action::PaintStroke { .. } => Some("PaintStroke"),
        Action::FillTerrain { .. } => Some("FillTerrain"),
        Action::ScatterTerrain { .. } => Some("ScatterTerrain"),
        Action::AdjustHeights { .. } => Some("AdjustHeights"),
        Action::FlattenHeights { .. } => Some("FlattenHeights"),
        Action::SmoothHeights { .. } => Some("SmoothHeights"),
        Action::RampHeights { .. } => Some("RampHeights"),
        Action::CliffHeights { .. } => Some("CliffHeights"),
        Action::DrawRoad { .. } => Some("DrawRoad"),
        Action::PaintZones { .. } => Some("PaintZones"),
        Action::Remove { .. } => Some("Remove"),
        Action::RemoveObjects { .. } => Some("RemoveObjects"),
        Action::Place { .. } => Some("Place"),
        Action::PlaceObjects { .. } => Some("PlaceObjects"),
        Action::ScatterObjects { .. } => Some("ScatterObjects"),
        Action::RenameZone { .. } => Some("RenameZone"),
        Action::SetZoneParent { .. } => Some("SetZoneParent"),
        Action::CreateZone { .. } => Some("CreateZone"),
        Action::DeleteZone { .. } => Some("DeleteZone"),
        Action::CreateAnchor { .. } => Some("CreateAnchor"),
        Action::MoveAnchor { .. } => Some("MoveAnchor"),
        Action::DeleteAnchor { .. } => Some("DeleteAnchor"),
        Action::SetPortal { .. } => Some("SetPortal"),
        Action::Reorder { .. } => Some("Reorder"),
        Action::SetSubLayer { .. } => Some("SetSubLayer"),
        Action::SetLook { .. } => Some("SetLook"),
        Action::Select { .. }
        | Action::ClearSelection
        | Action::Undo
        | Action::Redo
        | Action::Reopen => None,
    }
}
const EDIT_KINDS: [&str; 29] = [
    "Move",
    "SetField",
    "Paint",
    "PaintStroke",
    "FillTerrain",
    "ScatterTerrain",
    "AdjustHeights",
    "FlattenHeights",
    "SmoothHeights",
    "RampHeights",
    "CliffHeights",
    "DrawRoad",
    "PaintZones",
    "Remove",
    "RemoveObjects",
    "Place",
    "PlaceObjects",
    "ScatterObjects",
    "RenameZone",
    "SetZoneParent",
    "CreateZone",
    "DeleteZone",
    "CreateAnchor",
    "MoveAnchor",
    "DeleteAnchor",
    "SetPortal",
    "Reorder",
    "SetSubLayer",
    "SetLook",
];

/// One action of every edit kind, built only from uids, ids and plane
/// coordinates: no `Select`, no frame generation.
#[allow(clippy::too_many_lines)]
fn edits(expected: [u8; 32]) -> Vec<Action> {
    let main = || String::from("main");
    vec![
        Action::Move {
            uid: "marker_1".into(),
            x: 4,
            y: 2,
            expected,
        },
        Action::SetField {
            uid: "marker_1".into(),
            field: "label".into(),
            value: json!("Renamed marker"),
            expected,
        },
        Action::Paint {
            plane: main(),
            layer: 0,
            grid: "floor".into(),
            x: 0,
            y: 0,
            proto: Some("sand".into()),
            expected,
        },
        Action::PaintStroke {
            plane: main(),
            layer: 0,
            grid: "floor".into(),
            cells: vec![[0, 0], [1, 0]],
            proto: Some("sand".into()),
            by_terrain: false,
            expected,
        },
        Action::FillTerrain {
            plane: main(),
            layer: 0,
            grid: "floor".into(),
            x: 1,
            y: 1,
            proto: Some("sand".into()),
            contiguous: true,
            by_terrain: false,
            expected,
        },
        Action::ScatterTerrain {
            plane: main(),
            layer: 0,
            grid: "floor".into(),
            cells: vec![[0, 0], [0, 1], [5, 0], [5, 1]],
            palette: "speckle".into(),
            seed: 1234,
            expected,
        },
        Action::AdjustHeights {
            plane: main(),
            layer: 0,
            cells: vec![[0, 0], [1, 0]],
            amount: 8,
            walkable: false,
            expected,
        },
        Action::FlattenHeights {
            plane: main(),
            layer: 0,
            cells: vec![[0, 0], [1, 0]],
            target: -3,
            walkable: false,
            expected,
        },
        Action::SmoothHeights {
            plane: main(),
            layer: 0,
            cells: vec![[4, 4], [5, 5]],
            kernel: 1,
            walkable: false,
            expected,
        },
        Action::RampHeights {
            plane: main(),
            layer: 0,
            from: [0, 2],
            to: [4, 2],
            radius: 1,
            from_height: 0,
            to_height: 8,
            check_walkable: false,
            expected,
        },
        Action::CliffHeights {
            plane: main(),
            layer: 0,
            from: [0, 3],
            to: [5, 3],
            radius: 1,
            drop: tilewright_editor_ui::cliff::Side::Right,
            top: 6,
            bottom: -2,
            expected,
        },
        Action::DrawRoad {
            plane: main(),
            layer: 0,
            points: vec![[0, 4], [3, 4], [3, 1]],
            heights: Some(vec![0, 3, 6]),
            style: "cobble".into(),
            radius: None,
            seed: Some(77),
            check_walkable: false,
            by_terrain: false,
            expected,
        },
        Action::PaintZones {
            plane: main(),
            layer: 0,
            cells: vec![[6, 0]],
            zone: Some("path".into()),
            expected,
        },
        Action::Remove {
            uid: "marker_2".into(),
            expected,
        },
        // The trail marker and the west gate, by tile and stack index.
        Action::RemoveObjects {
            plane: main(),
            layer: 0,
            cells: vec![[0, 3], [3, 2]],
            protos: None,
            skip_layers: None,
            expected,
        },
        Action::Place {
            plane: main(),
            layer: 0,
            x: 2,
            y: 2,
            proto: "marker".into(),
            facing: None,
            look: None,
            expected,
        },
        Action::PlaceObjects {
            plane: main(),
            layer: 0,
            x: 3,
            y: 2,
            objects: vec![
                stamp_object("marker", [0, 0]),
                stamp_object("stone", [1, -1]),
            ],
            expected,
        },
        Action::ScatterObjects {
            plane: main(),
            layer: 0,
            cells: vec![[4, 0], [4, 1], [5, 0], [5, 1]],
            scatter: ObjectScatter {
                entries: vec![ScatterEntry {
                    proto: "bush".into(),
                    look: Some(VariantChoice::Variant("round".into())),
                    weight: 1,
                }],
                density: 1000,
                distance: 2,
                ground: None,
            },
            seed: 5,
            expected,
        },
        Action::RenameZone {
            plane: main(),
            zone: "path".into(),
            name: Some("Trail".into()),
            expected,
        },
        Action::SetZoneParent {
            plane: main(),
            zone: "path".into(),
            parent: Some("meadow".into()),
            expected,
        },
        Action::CreateZone {
            plane: main(),
            zone: "camp".into(),
            name: Some("Camp".into()),
            parent: None,
            expected,
        },
        Action::DeleteZone {
            plane: main(),
            zone: "spare".into(),
            expected,
        },
        Action::CreateAnchor {
            plane: main(),
            anchor: "camp".into(),
            x: 2,
            y: 2,
            expected,
        },
        Action::MoveAnchor {
            plane: main(),
            anchor: "arrival".into(),
            x: 6,
            y: 3,
            expected,
        },
        Action::DeleteAnchor {
            plane: main(),
            anchor: "lookout".into(),
            expected,
        },
        Action::SetPortal {
            uid: "gate_west".into(),
            target: Some(PortalTarget::Anchor {
                plane: main(),
                anchor: "arrival".into(),
            }),
            expected,
        },
        Action::Reorder {
            uid: "hedge_1".into(),
            to: StackMove::Up,
            expected,
        },
        Action::SetSubLayer {
            uid: "hedge_1".into(),
            sub_layer: 2,
            expected,
        },
        Action::SetLook {
            uid: "hedge_1".into(),
            look: Some(VariantChoice::Variant("round".into())),
            expected,
        },
    ]
}

#[test]
fn the_table_covers_every_edit_action() {
    let kinds: Vec<&str> = edits([0; 32]).iter().filter_map(edit_kind).collect();
    assert_eq!(kinds, EDIT_KINDS);
    for other in [
        Action::ClearSelection,
        Action::Undo,
        Action::Redo,
        Action::Reopen,
    ] {
        assert_eq!(edit_kind(&other), None);
    }
}

#[test]
fn every_edit_is_addressed_without_the_selection_and_carries_the_sessions_actor() {
    let dir = fixture_with(spare_zone);
    let mut agent = open(dir.path(), AGENT_ACTOR);
    let mut app = open(dir.path(), APP_ACTOR);
    let encoded_agent = Value::String(AGENT_ACTOR.into()).to_string();
    let encoded_app = Value::String(APP_ACTOR.into()).to_string();
    let expected = revision(&agent);
    for (agent_action, app_action) in edits(expected).into_iter().zip(edits(expected)) {
        let kind = edit_kind(&agent_action).unwrap();
        for session in [&agent, &app] {
            assert!(session.selection().is_none(), "{kind}");
        }
        let agent_sealed = sealed(&mut agent, agent_action);
        let app_sealed = sealed(&mut app, app_action);
        assert_eq!(actor_of(&agent_sealed), AGENT_ACTOR, "{kind}");
        assert_eq!(actor_of(&app_sealed), APP_ACTOR, "{kind}");
        // The actor is the only difference between the two transactions.
        assert_eq!(
            agent_sealed.replace(&encoded_agent, &encoded_app),
            app_sealed,
            "{kind}"
        );
        for session in [&agent, &app] {
            assert!(session.history().pending().is_none(), "{kind}");
            assert!(session.selection().is_none(), "{kind}");
        }
    }
}

/// The text a transaction writer wrote with the fixed actor, from the
/// sealed transaction of the same action.
type FixedText = Box<dyn Fn(&Value) -> String>;

#[test]
fn the_apps_transactions_are_byte_identical_to_the_fixed_actor_text() {
    let dir = fixture_with(|_| {});
    let mut session = open(dir.path(), APP_ACTOR);
    let expected = revision(&session);
    // Each of the three transaction writers, with the text it wrote when the
    // actor was the fixed string `editor:prototype`.
    let mut cases: Vec<(Action, FixedText)> = Vec::new();
    cases.push((
        Action::Paint {
            plane: "main".into(),
            layer: 0,
            grid: "floor".into(),
            x: 0,
            y: 0,
            proto: Some("sand".into()),
            expected,
        },
        Box::new(|_| {
            json!({"format":"tilewright.transaction/1","title":"Editor semantic action","actor":"editor:prototype","operations":[{"op":"terrain.set","plane":"main","layer":0,"grid":"floor","cells":[{"at":[0,0],"value":"sand","expect":"grass"}]}]}).to_string()
        }),
    ));
    cases.push((
        Action::Place {
            plane: "main".into(),
            layer: 0,
            x: 2,
            y: 2,
            proto: "marker".into(),
            facing: None,
            look: None,
            expected,
        },
        Box::new(|sealed| {
            let placed = sealed["operations"][0]["object"]["uid"].as_str().unwrap();
            format!(
                "{{\"format\":\"tilewright.transaction/1\",\"title\":\"Editor semantic action\",\"actor\":\"editor:prototype\",\"operations\":[{{\"op\":\"object.insert\",\"plane\":\"main\",\"layer\":0,\"at\":[2,2],\"object\":{{\"uid\":\"{placed}\",\"proto\":\"marker\",\"layer\":\"item\"}}}}]}}"
            )
        }),
    ));
    cases.push((
        Action::PlaceObjects {
            plane: "main".into(),
            layer: 0,
            x: 2,
            y: 2,
            objects: vec![stamp_object("marker", [0, 0]), stamp_object("stone", [1, -1])],
            expected,
        },
        Box::new(|sealed| {
            let first = sealed["operations"][0]["object"]["uid"].as_str().unwrap();
            let second = sealed["operations"][1]["object"]["uid"].as_str().unwrap();
            format!(
                "{{\"format\":\"tilewright.transaction/1\",\"title\":\"Editor semantic action\",\"actor\":\"editor:prototype\",\"operations\":[{{\"op\":\"object.insert\",\"plane\":\"main\",\"layer\":0,\"at\":[2,2],\"object\":{{\"uid\":\"{first}\",\"proto\":\"marker\",\"layer\":\"item\"}}}},{{\"op\":\"object.insert\",\"plane\":\"main\",\"layer\":0,\"at\":[3,1],\"object\":{{\"uid\":\"{second}\",\"proto\":\"stone\",\"layer\":\"item\",\"fields\":{{\"label\":\"New stone\",\"settings\":{{\"active\":false,\"visits\":0}}}}}}}}]}}"
            )
        }),
    ));
    cases.push((
        Action::RenameZone {
            plane: "main".into(),
            zone: "path".into(),
            name: Some("Trail".into()),
            expected,
        },
        Box::new(|_| {
            let operation = json!({"op": "set", "path": "planes/main/zones.jsonc",
                "pointer": ["zones", {"id": "path"}, "name"], "expect": "Stone path", "value": "Trail"});
            format!(
                "{{\"format\":\"tilewright.transaction/1\",\"title\":\"Editor semantic action\",\"actor\":\"editor:prototype\",\"operations\":[{operation}]}}"
            )
        }),
    ));
    for (action, before) in cases {
        let prepared = sealed(&mut session, action);
        let text = before(&serde_json::from_str(&prepared).unwrap());
        let mut history = History::new(WorldDocument::open(dir.path()).unwrap());
        let fixed = history
            .prepare(expected, "editor:action", &text)
            .unwrap()
            .sealed()
            .to_owned();
        assert_eq!(prepared, fixed);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_redo_keeps_the_edits_actor_and_an_undo_records_none() {
    let dir = fixture_with(|_| {});
    let mut session = open(dir.path(), AGENT_ACTOR);
    let mut records = Records::default();
    let expected = revision(&session);
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    session
        .dispatch(edits(expected).swap_remove(2), &mut records)
        .unwrap();
    let undo: Value = serde_json::from_str(&sealed(&mut session, Action::Undo)).unwrap();
    session.dispatch(Action::Undo, &mut records).unwrap();
    assert_eq!(actor_of(&sealed(&mut session, Action::Redo)), AGENT_ACTOR);
    // An undo replays World's inverse of the published edit, which records
    // no actor; a redo replays the edit itself, with its actor.
    assert!(undo["actor"].is_null());
    assert_eq!(records.inverses.len(), 2);
    assert_eq!(session.history().depths(), (0, 1));
}

/// A fixture whose `marker_1` label is 70,000 bytes long, and the edit of
/// that label.
fn oversized_label() -> (tempfile::TempDir, Session, Action) {
    let dir = fixture_with(|root| {
        edit_json(root, "profile/schema/object.jsonc", |schema| {
            schema["fields"]["label"]["max_length"] = Value::from(80_000);
        });
        edit_json(root, CHUNK, |chunk| {
            chunk["objects"][0]["fields"]["label"] = Value::String("a".repeat(70_000));
        });
    });
    let session = open(dir.path(), AGENT_ACTOR);
    let action = Action::SetField {
        uid: "marker_1".into(),
        field: "label".into(),
        value: json!("b".repeat(100)),
        expected: revision(&session),
    };
    (dir, session, action)
}

#[test]
fn an_edit_of_a_large_file_is_published() {
    let (dir, mut session, action) = oversized_label();
    let original = fs::read(dir.path().join(CHUNK)).unwrap();
    // It prepares on every platform, as one changed file.
    session
        .dry_run(action.clone(), |prepared| {
            assert_eq!(prepared.change.changed().count(), 1);
        })
        .unwrap();
    // Publishing is checked on Linux only; elsewhere World refuses it.
    if !cfg!(target_os = "linux") {
        return;
    }
    // There is no size gate: the edit publishes as any other.
    let mut records = Records::default();
    session.dispatch(action, &mut records).unwrap();
    assert_eq!(records.inverses.len(), 1);
    assert_ne!(fs::read(dir.path().join(CHUNK)).unwrap(), original);
    assert!(session.history().pending().is_none());
    assert_eq!(session.status().phase, SessionPhase::Ready);
}

#[test]
fn a_dry_run_shows_the_prepared_files_result_and_notes_and_publishes_nothing() {
    let dir = fixture_with(|_| {});
    let mut session = open(dir.path(), AGENT_ACTOR);
    let original = fs::read(dir.path().join(CHUNK)).unwrap();
    let base = revision(&session);
    let action = Action::Remove {
        uid: "marker_2".into(),
        expected: base,
    };
    session
        .dry_run(action, |prepared| {
            let result = prepared.change.world().source_digest();
            assert_ne!(result, base);
            let files: Vec<_> = prepared.change.changed().collect();
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].path, CHUNK);
            let (before, after) = (files[0].before.as_ref(), files[0].after.as_ref());
            assert!(after.unwrap().len() < before.unwrap().len());
            assert!(!prepared.notes.is_empty());
        })
        .unwrap();
    assert_eq!(revision(&session), base);
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), original);
    assert!(session.notes().is_empty());
    assert!(session.history().pending().is_none());
}

/// Dispatch `action` and expect a refusal with `code`.
fn refused(session: &mut Session, action: Action, records: &mut Records) -> RefusalCode {
    let error = session.dispatch(action, records).unwrap_err();
    assert!(!error.code().as_str().is_empty());
    assert!(!error.message().is_empty());
    assert_eq!(error.to_string(), error.message());
    error.code()
}

#[test]
#[allow(clippy::too_many_lines)]
fn refusals_carry_codes_by_meaning() {
    let dir = fixture_with(|_| {});
    let mut session = open(dir.path(), AGENT_ACTOR);
    let mut records = Records::default();
    let expected = revision(&session);
    let paint = |x: i64, proto: &str, expected: [u8; 32]| Action::Paint {
        plane: "main".into(),
        layer: 0,
        grid: "floor".into(),
        x,
        y: 0,
        proto: Some(proto.into()),
        expected,
    };
    let stroke = |cells: Vec<[i64; 2]>| Action::PaintStroke {
        plane: "main".into(),
        layer: 0,
        grid: "floor".into(),
        cells,
        proto: Some("sand".into()),
        by_terrain: false,
        expected,
    };
    let cases: Vec<(Action, RefusalCode)> = vec![
        (paint(0, "sand", [0; 32]), RefusalCode::RevisionStale),
        (paint(100, "sand", expected), RefusalCode::ScopeOutsideView),
        (paint(0, "stone", expected), RefusalCode::GrantMissing),
        (
            Action::Remove {
                uid: "nowhere".into(),
                expected,
            },
            RefusalCode::TargetUnknown,
        ),
        // Tiles that hold no object: nothing to remove.
        (
            Action::RemoveObjects {
                plane: "main".into(),
                layer: 0,
                cells: vec![[5, 5], [6, 5]],
                protos: None,
                skip_layers: None,
                expected,
            },
            RefusalCode::ChangeNone,
        ),
        (
            Action::CreateZone {
                plane: "main".into(),
                zone: "meadow".into(),
                name: None,
                parent: None,
                expected,
            },
            RefusalCode::TargetExists,
        ),
        (
            Action::CreateZone {
                plane: "main".into(),
                zone: "Not An Id".into(),
                name: None,
                parent: None,
                expected,
            },
            RefusalCode::InputIdentifier,
        ),
        (
            Action::DeleteAnchor {
                plane: "main".into(),
                anchor: "arrival".into(),
                expected,
            },
            RefusalCode::TargetInUse,
        ),
        (
            Action::SetZoneParent {
                plane: "main".into(),
                zone: "meadow".into(),
                parent: Some("meadow.pond".into()),
                expected,
            },
            RefusalCode::HierarchyCycle,
        ),
        (stroke(vec![[1, 0], [0, 0]]), RefusalCode::InputInvalid),
        (stroke(Vec::new()), RefusalCode::InputBudget),
        (
            Action::MoveAnchor {
                plane: "main".into(),
                anchor: "arrival".into(),
                x: 7,
                y: 3,
                expected,
            },
            RefusalCode::ChangeNone,
        ),
        (
            Action::SetZoneParent {
                plane: "other".into(),
                zone: "meadow".into(),
                parent: None,
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::Select {
                generation: u64::MAX,
                key: SelectionKey::Object {
                    uid: "marker_1".into(),
                },
            },
            RefusalCode::SelectionStale,
        ),
        (Action::Undo, RefusalCode::HistoryNothingToUndo),
        (Action::Redo, RefusalCode::HistoryNothingToRedo),
        (
            Action::SetField {
                uid: "marker_1".into(),
                field: "label".into(),
                value: json!(12),
                expected,
            },
            RefusalCode::WorldRefused,
        ),
    ];
    let mut cases = cases;
    cases.extend(granted_refusals(expected));
    let kinds: BTreeSet<&str> = cases.iter().filter_map(|(a, _)| edit_kind(a)).collect();
    assert_eq!(
        kinds,
        EDIT_KINDS.into_iter().collect(),
        "one case per edit kind"
    );
    let mut seen = BTreeSet::new();
    for (action, code) in cases {
        let name = format!("{action:?}");
        assert_eq!(refused(&mut session, action, &mut records), code, "{name}");
        assert!(session.history().pending().is_none(), "{name}");
        seen.insert(code);
    }
    // A failed recovery retention publishes nothing and leaves nothing
    // prepared.
    let original = fs::read(dir.path().join(CHUNK)).unwrap();
    records.fail = true;
    assert_eq!(
        refused(&mut session, paint(0, "sand", expected), &mut records),
        RefusalCode::RecoveryFailed
    );
    records.fail = false;
    assert!(session.history().pending().is_none());
    assert!(records.inverses.is_empty());
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), original);
    // A source change behind the session's back is found before preparing.
    let chunk = dir.path().join(CHUNK);
    let mut text = fs::read(&chunk).unwrap();
    text.extend_from_slice(b"\n");
    fs::write(&chunk, text).unwrap();
    assert_eq!(
        refused(&mut session, paint(0, "sand", expected), &mut records),
        RefusalCode::SourceChanged
    );
    assert!(!seen.contains(&RefusalCode::Internal));
}

fn main_plane() -> String {
    "main".into()
}
fn stamp_object(proto: &str, offset: [i64; 2]) -> StampObject {
    StampObject {
        proto: proto.into(),
        offset,
        look: None,
    }
}

/// One coded refusal or more for every edit kind, on the neutral fixture,
/// where every kind is granted. The codes are the check that failed.
#[allow(clippy::too_many_lines)]
fn granted_refusals(expected: [u8; 32]) -> Vec<(Action, RefusalCode)> {
    vec![
        // Prototype granted, object outside the active view.
        (
            Action::Move {
                uid: "marker_negative".into(),
                x: 1,
                y: 1,
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        // Granted per uid, destination outside the view.
        (
            Action::Move {
                uid: "marker_1".into(),
                x: 100,
                y: 1,
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::Move {
                uid: "nowhere".into(),
                x: 1,
                y: 1,
                expected,
            },
            RefusalCode::TargetUnknown,
        ),
        (
            Action::SetField {
                uid: "marker_negative".into(),
                field: "label".into(),
                value: json!("moved"),
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        // A field the prototype grant does not list.
        (
            Action::SetField {
                uid: "marker_2".into(),
                field: "settings".into(),
                value: json!({}),
                expected,
            },
            RefusalCode::GrantMissing,
        ),
        (
            Action::PaintZones {
                plane: main_plane(),
                layer: 0,
                cells: vec![[100, 0]],
                zone: Some("path".into()),
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::PaintZones {
                plane: main_plane(),
                layer: 0,
                cells: vec![[6, 0]],
                zone: Some("nowhere".into()),
                expected,
            },
            RefusalCode::TargetUnknown,
        ),
        (
            Action::Remove {
                uid: "marker_negative".into(),
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::FillTerrain {
                plane: main_plane(),
                layer: 0,
                grid: "floor".into(),
                x: 100,
                y: 0,
                proto: Some("sand".into()),
                contiguous: true,
                by_terrain: false,
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::FillTerrain {
                plane: main_plane(),
                layer: 0,
                grid: "floor".into(),
                x: 1,
                y: 1,
                proto: Some("stone".into()),
                contiguous: false,
                by_terrain: false,
                expected,
            },
            RefusalCode::GrantMissing,
        ),
        (
            Action::FillTerrain {
                plane: main_plane(),
                layer: 0,
                grid: "floor".into(),
                x: 5,
                y: 0,
                proto: Some("sand".into()),
                contiguous: true,
                by_terrain: false,
                expected,
            },
            RefusalCode::ChangeNone,
        ),
        (
            Action::FillTerrain {
                plane: main_plane(),
                layer: 0,
                grid: "edge".into(),
                x: 1,
                y: 1,
                proto: Some("sand".into()),
                contiguous: true,
                by_terrain: false,
                expected,
            },
            RefusalCode::GrantMissing,
        ),
        (
            Action::ScatterTerrain {
                plane: main_plane(),
                layer: 0,
                grid: "floor".into(),
                cells: vec![[100, 0]],
                palette: "speckle".into(),
                seed: 1,
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::ScatterTerrain {
                plane: main_plane(),
                layer: 0,
                grid: "floor".into(),
                cells: vec![[1, 1]],
                palette: "unknown".into(),
                seed: 1,
                expected,
            },
            RefusalCode::GrantMissing,
        ),
        (
            Action::AdjustHeights {
                plane: main_plane(),
                layer: 0,
                cells: vec![[0, 100]],
                amount: -1,
                walkable: false,
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::FlattenHeights {
                plane: main_plane(),
                layer: 0,
                cells: vec![[0, 100]],
                target: 2,
                walkable: false,
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::SmoothHeights {
                plane: main_plane(),
                layer: 0,
                cells: vec![[0, 100]],
                kernel: 1,
                walkable: false,
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::RampHeights {
                plane: main_plane(),
                layer: 0,
                from: [0, 0],
                to: [0, 100],
                radius: 0,
                from_height: 0,
                to_height: 2,
                check_walkable: false,
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::DrawRoad {
                plane: main_plane(),
                layer: 0,
                points: vec![[0, 0], [0, 100]],
                heights: Some(vec![0, 2]),
                style: "cobble".into(),
                radius: None,
                seed: Some(1),
                check_walkable: false,
                by_terrain: false,
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::CliffHeights {
                plane: main_plane(),
                layer: 0,
                from: [0, 0],
                to: [0, 100],
                radius: 1,
                drop: tilewright_editor_ui::cliff::Side::Left,
                top: 2,
                bottom: 0,
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::Place {
                plane: main_plane(),
                layer: 0,
                x: 100,
                y: 0,
                proto: "marker".into(),
                facing: None,
                look: None,
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::Place {
                plane: main_plane(),
                layer: 0,
                x: 1,
                y: 1,
                proto: "grass".into(),
                facing: None,
                look: None,
                expected,
            },
            RefusalCode::GrantMissing,
        ),
        // A stamp is refused whole: one member outside the view, or one
        // member's prototype not granted, refuses every member.
        (
            Action::PlaceObjects {
                plane: main_plane(),
                layer: 0,
                x: 7,
                y: 1,
                objects: vec![
                    stamp_object("marker", [0, 0]),
                    stamp_object("marker", [1, 0]),
                ],
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::PlaceObjects {
                plane: main_plane(),
                layer: 0,
                x: 1,
                y: 1,
                objects: vec![
                    stamp_object("marker", [0, 0]),
                    stamp_object("grass", [1, 0]),
                ],
                expected,
            },
            RefusalCode::GrantMissing,
        ),
        (
            Action::PlaceObjects {
                plane: main_plane(),
                layer: 0,
                x: 1,
                y: 1,
                objects: Vec::new(),
                expected,
            },
            RefusalCode::InputInvalid,
        ),
        (
            Action::PlaceObjects {
                plane: main_plane(),
                layer: 0,
                x: 1,
                y: 1,
                objects: vec![stamp_object("marker", [0, 0]); 65],
                expected,
            },
            RefusalCode::InputBudget,
        ),
        // A scatter of a prototype that is not granted.
        (
            Action::ScatterObjects {
                plane: main_plane(),
                layer: 0,
                cells: vec![[1, 1]],
                scatter: ObjectScatter {
                    entries: vec![ScatterEntry {
                        proto: "grass".into(),
                        look: None,
                        weight: 1,
                    }],
                    density: 1000,
                    distance: 1,
                    ground: None,
                },
                seed: 1,
                expected,
            },
            RefusalCode::GrantMissing,
        ),
        (
            Action::RenameZone {
                plane: main_plane(),
                zone: "path".into(),
                name: Some("Stone path".into()),
                expected,
            },
            RefusalCode::ChangeNone,
        ),
        (
            Action::RenameZone {
                plane: main_plane(),
                zone: "path".into(),
                name: Some("x".repeat(257)),
                expected,
            },
            RefusalCode::InputBudget,
        ),
        (
            Action::SetZoneParent {
                plane: main_plane(),
                zone: "path".into(),
                parent: Some("nowhere".into()),
                expected,
            },
            RefusalCode::TargetUnknown,
        ),
        (
            Action::DeleteZone {
                plane: main_plane(),
                zone: "meadow".into(),
                expected,
            },
            RefusalCode::TargetInUse,
        ),
        (
            Action::CreateAnchor {
                plane: main_plane(),
                anchor: "camp".into(),
                x: 100,
                y: 0,
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::CreateAnchor {
                plane: main_plane(),
                anchor: "arrival".into(),
                x: 1,
                y: 1,
                expected,
            },
            RefusalCode::TargetExists,
        ),
        (
            Action::MoveAnchor {
                plane: main_plane(),
                anchor: "lookout".into(),
                x: 1,
                y: 1,
                expected,
            },
            RefusalCode::ScopeOutsideView,
        ),
        (
            Action::DeleteAnchor {
                plane: main_plane(),
                anchor: "nowhere".into(),
                expected,
            },
            RefusalCode::TargetUnknown,
        ),
        (
            Action::SetPortal {
                uid: "marker_1".into(),
                target: None,
                expected,
            },
            RefusalCode::GrantMissing,
        ),
        (
            Action::SetPortal {
                uid: "gate_east".into(),
                target: Some(PortalTarget::Anchor {
                    plane: main_plane(),
                    anchor: "arrival".into(),
                }),
                expected,
            },
            RefusalCode::ChangeNone,
        ),
        (
            Action::SetPortal {
                uid: "gate_west".into(),
                target: Some(PortalTarget::Anchor {
                    plane: "nowhere".into(),
                    anchor: "arrival".into(),
                }),
                expected,
            },
            RefusalCode::TargetUnknown,
        ),
        (
            Action::Reorder {
                uid: "hedge_2".into(),
                to: StackMove::Top,
                expected,
            },
            RefusalCode::ChangeNone,
        ),
        (
            Action::SetSubLayer {
                uid: "missing".into(),
                sub_layer: 1,
                expected,
            },
            RefusalCode::TargetUnknown,
        ),
        (
            Action::SetLook {
                uid: "missing".into(),
                look: None,
                expected,
            },
            RefusalCode::TargetUnknown,
        ),
        (
            Action::SetLook {
                uid: "hedge_1".into(),
                look: None,
                expected,
            },
            RefusalCode::ChangeNone,
        ),
    ]
}

#[test]
fn an_ungranted_catalog_refuses_every_edit_kind_as_grant_missing() {
    let dir = fixture_with(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"] = json!({
                "movable_uids": [], "terrain": [], "fields": [], "objects": [],
                "zones": {"paint": false, "manage": false},
                "anchors": {"edit": false},
            });
        });
        spare_zone(root);
    });
    let mut session = open(dir.path(), AGENT_ACTOR);
    let mut records = Records::default();
    for action in edits(revision(&session)) {
        let kind = edit_kind(&action).unwrap();
        assert_eq!(
            refused(&mut session, action, &mut records),
            RefusalCode::GrantMissing,
            "{kind}"
        );
    }
    assert!(records.inverses.is_empty());
}

#[test]
fn objects_carried_in_an_inventory_are_unsupported_targets() {
    let dir = fixture_with(|root| {
        edit_json(root, CHUNK, |chunk| {
            chunk["objects"][0]["inventory"] = json!([{"uid": "carried_marker", "proto": "marker", "fields": {"label": "Carried"}}]);
            chunk["objects"][2]["inventory"] = json!([{"uid": "carried_gate", "proto": "gate"}]);
        });
    });
    let mut session = open(dir.path(), AGENT_ACTOR);
    let mut records = Records::default();
    let expected = revision(&session);
    for action in [
        Action::Move {
            uid: "carried_marker".into(),
            x: 1,
            y: 1,
            expected,
        },
        Action::SetField {
            uid: "carried_marker".into(),
            field: "label".into(),
            value: json!("Moved"),
            expected,
        },
        Action::Remove {
            uid: "carried_marker".into(),
            expected,
        },
        Action::SetPortal {
            uid: "carried_gate".into(),
            target: None,
            expected,
        },
        Action::Reorder {
            uid: "carried_marker".into(),
            to: StackMove::Up,
            expected,
        },
        Action::SetSubLayer {
            uid: "carried_marker".into(),
            sub_layer: 1,
            expected,
        },
        Action::SetLook {
            uid: "carried_marker".into(),
            look: None,
            expected,
        },
    ] {
        let kind = edit_kind(&action).unwrap();
        assert_eq!(
            refused(&mut session, action, &mut records),
            RefusalCode::TargetUnsupported,
            "{kind}"
        );
    }
}

/// Edits the chunk after the inverse is retained, so publication fails.
struct ConcurrentEdit {
    chunk: std::path::PathBuf,
}
impl RecoveryStore for ConcurrentEdit {
    fn retain(&mut self, _inverse: &str) -> Result<(), String> {
        let bytes = fs::read_to_string(&self.chunk).unwrap();
        fs::write(&self.chunk, format!("// concurrent writer\n{bytes}")).unwrap();
        Ok(())
    }
}

#[test]
fn blocked_and_failed_publication_have_their_own_codes() {
    let dir = fixture_with(|_| {});
    let mut session = open(dir.path(), AGENT_ACTOR);
    let mut records = Records::default();
    // A stroke begun while the session was ready.
    session
        .dispatch(
            Action::Select {
                generation: session.generation(),
                key: SelectionKey::Cell {
                    plane: main_plane(),
                    layer: 0,
                    grid: "floor".into(),
                    x: 0,
                    y: 0,
                },
            },
            &mut records,
        )
        .unwrap();
    let key = session.selection().unwrap().clone();
    let inspected = tilewright_editor_ui::inspector::inspect(
        session.world(),
        session.catalog(),
        session.selection(),
        session.generation(),
        revision(&session),
    );
    let mut tools = tilewright_editor_ui::tools::ToolState::default();
    tools.set_mode(tilewright_editor_ui::tools::ToolMode::Terrain);
    tools
        .choose_terrain(session.catalog(), "floor", "sand")
        .unwrap();
    tools.begin_stroke(&inspected, &key, false).unwrap();
    let stroke = tools.stroke().unwrap().clone();
    assert!(session.stroke_changes(&stroke).is_ok());
    let expected = revision(&session);
    let mut failing = ConcurrentEdit {
        chunk: dir.path().join(CHUNK),
    };
    let error = session
        .dispatch(edits(expected).swap_remove(2), &mut failing)
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::PublishFailed, "{error}");
    assert_eq!(session.status().phase, SessionPhase::Blocked);
    // Blocked, with the failed change kept for inspection.
    assert!(session.history().pending().is_some());
    // The preview says so as dispatch does.
    let refusal = session.stroke_changes(&stroke).unwrap_err();
    assert_eq!(refusal.code(), RefusalCode::SessionBlocked);
    assert_eq!(
        refusal.message(),
        "session blocked: inspect recovery and reopen explicitly"
    );
    assert_eq!(
        session.prepare_refusal(),
        Some(tilewright_editor_ui::PrepareRefusal::Blocked)
    );
    for action in [Action::Undo, Action::Redo, edits(expected).swap_remove(2)] {
        assert_eq!(
            refused(&mut session, action, &mut records),
            RefusalCode::SessionBlocked
        );
    }
    assert_eq!(
        refused(&mut session, Action::Reopen, &mut records),
        RefusalCode::ReopenBlocked
    );
}

#[test]
fn an_ungranted_prototype_is_grant_missing_even_when_carried() {
    let dir = fixture_with(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["objects"]
                .as_array_mut()
                .unwrap()
                .retain(|grant| grant["proto"] != "lamp");
        });
        edit_json(root, CHUNK, |chunk| {
            chunk["objects"][0]["inventory"] =
                json!([{"uid": "carried_lamp", "proto": "lamp", "fields": {"label": "Lamp"}}]);
        });
    });
    let mut session = open(dir.path(), AGENT_ACTOR);
    let mut records = Records::default();
    let expected = revision(&session);
    for action in [
        Action::Move {
            uid: "carried_lamp".into(),
            x: 1,
            y: 1,
            expected,
        },
        Action::SetField {
            uid: "carried_lamp".into(),
            field: "label".into(),
            value: json!("Moved"),
            expected,
        },
        Action::Remove {
            uid: "carried_lamp".into(),
            expected,
        },
    ] {
        let kind = edit_kind(&action).unwrap();
        assert_eq!(
            refused(&mut session, action, &mut records),
            RefusalCode::GrantMissing,
            "{kind}"
        );
    }
}

#[test]
fn a_per_uid_move_needs_an_object_in_the_active_plane_and_layer() {
    let dir = fixture_with(|root| {
        edit_json(root, "world.jsonc", |world| {
            world["planes"] = json!(["main", "other"]);
        });
        let directory = root.join("planes/other/layers/0");
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            root.join("planes/other/plane.jsonc"),
            r#"{"format":"tilewright.plane/1","id":"other","kind":"shared","chunk_size":32}"#,
        )
        .unwrap();
        fs::write(
            directory.join("0_0.jsonc"),
            json!({"format": "tilewright.chunk/1", "plane": "other", "layer": 0,
                "chunk": [0, 0], "objects": [{"uid": "elsewhere_marker", "at": [1, 1],
                "proto": "marker", "layer": "item"}]})
            .to_string(),
        )
        .unwrap();
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["movable_uids"] = json!(["marker_1", "elsewhere_marker"]);
        });
    });
    let mut session = open(dir.path(), AGENT_ACTOR);
    let mut records = Records::default();
    let expected = revision(&session);
    let to_view = |uid: &str| Action::Move {
        uid: uid.into(),
        x: 1,
        y: 1,
        expected,
    };
    assert_eq!(
        refused(&mut session, to_view("elsewhere_marker"), &mut records),
        RefusalCode::ScopeOutsideView
    );
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    // Granted per uid, the placed object in the view still moves.
    session.dispatch(to_view("marker_1"), &mut records).unwrap();
}

#[test]
fn every_edit_kind_publishes_at_once_as_one_undo_step() {
    // Publication is checked on Linux only; other platforms refuse it.
    if !cfg!(target_os = "linux") {
        return;
    }
    for index in 0..EDIT_KINDS.len() {
        let dir = fixture_with(spare_zone);
        let mut session = open(dir.path(), AGENT_ACTOR);
        let mut records = Records::default();
        let before = revision(&session);
        let action = edits(before).swap_remove(index);
        let kind = edit_kind(&action).unwrap();
        session
            .dispatch(action, &mut records)
            .unwrap_or_else(|error| panic!("{kind}: {} {error}", error.code()));
        // Published in the same call: nothing prepared is left, the
        // committed revision moved and one inverse was retained.
        let after = revision(&session);
        assert_ne!(after, before, "{kind}");
        assert!(session.history().pending().is_none(), "{kind}");
        assert_eq!(session.status().phase, SessionPhase::Ready, "{kind}");
        assert_eq!(session.status().applied, Some(true), "{kind}");
        assert_eq!(session.history().depths(), (1, 0), "{kind}");
        assert_eq!(records.inverses.len(), 1, "{kind}");
        assert_eq!(
            session.applied_steps().last().unwrap().after,
            after,
            "{kind}"
        );
        // Undo and Redo publish too, each one step.
        session.dispatch(Action::Undo, &mut records).unwrap();
        assert_eq!(revision(&session), before, "{kind}");
        assert_eq!(session.history().depths(), (0, 1), "{kind}");
        session.dispatch(Action::Redo, &mut records).unwrap();
        assert_eq!(revision(&session), after, "{kind}");
        assert_eq!(session.history().depths(), (1, 0), "{kind}");
        assert_eq!(records.inverses.len(), 3, "{kind}");
        assert!(session.history().pending().is_none(), "{kind}");
    }
}

#[test]
fn a_check_refusal_publishes_nothing_and_a_dry_run_changes_nothing() {
    let dir = fixture_with(|_| {});
    let mut session = open(dir.path(), AGENT_ACTOR);
    let mut records = Records::default();
    let before = revision(&session);
    let chunk = fs::read(dir.path().join(CHUNK)).unwrap();
    let action = edits(before).swap_remove(2);
    let error = session
        .dispatch_checked(action.clone(), &mut records, |prepared| {
            assert!(prepared.change.changed().next().is_some());
            Err(tilewright_editor_ui::SessionError::new(
                RefusalCode::TargetUnsupported,
                "cannot be drawn",
            ))
        })
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::TargetUnsupported);
    assert_eq!(session.status().message, "cannot be drawn");
    let sealed = session
        .dry_run(action, |prepared| prepared.change.sealed().to_owned())
        .unwrap();
    assert!(!sealed.is_empty());
    for _ in 0..2 {
        assert!(session.history().pending().is_none());
        assert_eq!(revision(&session), before);
        assert_eq!(session.history().depths(), (0, 0));
        assert!(records.inverses.is_empty());
        assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), chunk);
    }
    // A dry run takes only an edit, Undo or Redo.
    let error = session.dry_run(Action::ClearSelection, |_| ()).unwrap_err();
    assert_eq!(error.code(), RefusalCode::InputInvalid);
}

#[test]
fn notes_stay_through_selections_until_the_next_published_change() {
    // Publication is checked on Linux only; other platforms refuse it.
    if !cfg!(target_os = "linux") {
        return;
    }
    let dir = fixture_with(|_| {});
    let mut session = open(dir.path(), AGENT_ACTOR);
    let mut records = Records::default();
    let place = Action::Place {
        plane: main_plane(),
        layer: 0,
        x: 2,
        y: 2,
        proto: "stone".into(),
        facing: None,
        look: None,
        expected: revision(&session),
    };
    session.dispatch(place, &mut records).unwrap();
    let notes = session.notes().to_vec();
    assert!(!notes.is_empty());
    // A selection and a clear, and a refused edit, leave them.
    session
        .dispatch(
            Action::Select {
                generation: session.generation(),
                key: SelectionKey::Cell {
                    plane: main_plane(),
                    layer: 0,
                    grid: "floor".into(),
                    x: 0,
                    y: 0,
                },
            },
            &mut records,
        )
        .unwrap();
    session
        .dispatch(Action::ClearSelection, &mut records)
        .unwrap();
    let stale = Action::Remove {
        uid: "marker_1".into(),
        expected: [7; 32],
    };
    assert!(session.dispatch(stale, &mut records).is_err());
    assert_eq!(session.notes(), notes);
    // The next published change replaces them: Undo of the placement has
    // notes of its own, or none.
    session.dispatch(Action::Undo, &mut records).unwrap();
    assert_ne!(session.notes(), notes);
}
