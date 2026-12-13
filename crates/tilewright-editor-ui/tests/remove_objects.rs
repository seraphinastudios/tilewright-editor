// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Area object removal (`Action::RemoveObjects`,
//! `decisions/0018-remove-objects.md`): every granted top-level object on
//! the covered tiles, with its inventory, as one transaction of one
//! `object.remove` per object, addressed by tile and stack index, cells in
//! order and each tile from the top of its stack down. Granted against
//! ungranted, the filter, inventory, objects with and without a uid,
//! stacks, the summary and per-object warnings, the cap (measured worst
//! case included), the refusal order, preview against dispatch, replay,
//! undo and redo. The fixture is a temporary copy of the neutral sample
//! with objects added to chunk `0_0`. Dry runs run everywhere; publication
//! is checked on Linux only.
use serde_json::{Value, json};
use std::{fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewLimits, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::remove_objects::{
    MAXIMUM_FILTER_PROTOS, MAXIMUM_REMOVED_OBJECTS, Removal, RemovalPlan,
};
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
fn open_with(root: &Path, document: WorldDocument) -> Session {
    let _ = root;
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
        Actor::new("agent:remove").unwrap(),
    )
}
fn open(root: &Path) -> Session {
    open_with(root, WorldDocument::open(root).unwrap())
}
/// An object on chunk-local tile `at` of chunk `0_0`.
fn object(uid: Option<&str>, proto: &str, at: [i64; 2]) -> Value {
    let mut object = json!({"at": at, "proto": proto, "layer": "item"});
    if let Some(uid) = uid {
        object["uid"] = json!(uid);
    }
    object
}
/// The sample with the view `[0, 0, 16, 16]`, `crate` no longer granted,
/// these objects appended to chunk `0_0`, then `configure`. The sample's
/// own objects stay: `marker_1` (3, 2), `marker_2` (1, 4), the portals
/// `gate_east` (7, 0, to anchor `arrival` at (7, 3)) and `gate_west`
/// (0, 3, to (-2, 2)).
fn fixture_with(
    objects: Vec<Value>,
    configure: impl FnOnce(&Path),
) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        catalog["view"]["bounds"] = json!([0, 0, 16, 16]);
        catalog["editing"]["objects"]
            .as_array_mut()
            .unwrap()
            .retain(|grant| grant["proto"] != "crate");
    });
    edit_json(dir.path(), CHUNK, |chunk| {
        chunk["objects"].as_array_mut().unwrap().extend(objects);
    });
    configure(dir.path());
    let session = open(dir.path());
    (dir, session)
}
/// A stack on (5, 5): a marker with a uid, an ungranted crate, a bush
/// without a uid holding two objects, and a marker without a uid on top;
/// a lone bush with a uid on (6, 5); a stone on (7, 3), where anchor
/// `arrival` and the portal `gate_east` lead.
fn stacked() -> Vec<Value> {
    let mut bush = object(None, "bush", [5, 5]);
    bush["inventory"] = json!([{"uid": "held_a", "proto": "marker"}, {"proto": "marker",
        "inventory": [{"uid": "held_b", "proto": "marker"}]}]);
    vec![
        object(Some("low_marker"), "marker", [5, 5]),
        object(Some("crate_1"), "crate", [5, 5]),
        bush,
        object(None, "marker", [5, 5]),
        object(Some("bush_1"), "bush", [6, 5]),
        object(Some("stone_1"), "stone", [7, 3]),
    ]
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
fn action(session: &Session, cells: &[[i64; 2]], protos: Option<&[&str]>) -> Action {
    Action::RemoveObjects {
        plane: "main".into(),
        layer: 0,
        cells: cells.to_vec(),
        protos: protos.map(|protos| protos.iter().map(|&p| p.to_owned()).collect()),
        skip_layers: None,
        expected: revision(session),
    }
}
fn plan(
    session: &Session,
    cells: &[[i64; 2]],
    protos: Option<&[&str]>,
) -> Result<RemovalPlan, RefusalCode> {
    let protos: Option<Vec<String>> =
        protos.map(|protos| protos.iter().map(|&p| p.to_owned()).collect());
    session
        .remove_objects_changes(
            "main",
            0,
            cells,
            (protos.as_deref(), None),
            revision(session),
        )
        .map_err(|error| error.code())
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
fn refusal(session: &mut Session, action: Action) -> (RefusalCode, String) {
    let error = session.dry_run(action, |_| ()).unwrap_err();
    assert!(session.history().pending().is_none());
    (error.code(), error.message().to_owned())
}
/// The removals the sealed transaction's operations address, in order.
fn removals_of(sealed: &Value) -> Vec<Removal> {
    sealed["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|operation| {
            assert_eq!(operation["op"], "object.remove");
            assert_eq!(operation["plane"], "main");
            assert_eq!(operation["layer"], 0);
            assert!(operation.get("uid").is_none());
            let expect = operation["expect"].as_object().unwrap();
            assert!(expect.keys().all(|key| key == "proto" || key == "uid"));
            Removal {
                at: [
                    operation["at"][0].as_i64().unwrap(),
                    operation["at"][1].as_i64().unwrap(),
                ],
                index: usize::try_from(operation["index"].as_u64().unwrap()).unwrap(),
                proto: expect["proto"].as_str().unwrap().to_owned(),
                uid: expect
                    .get("uid")
                    .map(|uid| uid.as_str().unwrap().to_owned()),
            }
        })
        .collect()
}
fn removal(at: [i64; 2], index: usize, proto: &str, uid: Option<&str>) -> Removal {
    Removal {
        at,
        index,
        proto: proto.into(),
        uid: uid.map(str::to_owned),
    }
}
/// The prototypes and uids of the top-level objects on chunk `0_0`'s
/// local tile `at`, bottom first.
fn stack(session: &Session, at: [u16; 2]) -> Vec<(String, Option<String>)> {
    session.world().planes()["main"].chunks[&(0, 0, 0)]
        .objects
        .iter()
        .filter(|object| object.at == Some(at))
        .map(|object| (object.proto.clone(), object.uid.clone()))
        .collect()
}

#[test]
fn granted_objects_go_from_the_top_of_each_stack_and_ungranted_ones_stay() {
    let (_dir, mut session) = fixture_with(stacked(), |_| {});
    let cells = [[5, 5], [6, 5]];
    let expected = vec![
        removal([5, 5], 3, "marker", None),
        removal([5, 5], 2, "bush", None),
        removal([5, 5], 0, "marker", Some("low_marker")),
        removal([6, 5], 0, "bush", Some("bush_1")),
    ];
    let found = plan(&session, &cells, None).unwrap();
    assert_eq!(found.removals, expected);
    assert_eq!(found.ungranted, 1);
    let (sealed, notes) = {
        let drawn = action(&session, &cells, None);
        dry(&mut session, drawn)
    };
    assert_eq!(removals_of(&sealed), expected);
    // An object without a uid is guarded by its prototype alone.
    assert_eq!(
        sealed["operations"][0]["expect"],
        json!({"proto": "marker"})
    );
    assert_eq!(
        sealed["operations"][2]["expect"],
        json!({"proto": "marker", "uid": "low_marker"})
    );
    assert_eq!(
        notes[1],
        "1 object on the covered tiles is not granted by the catalog and stays."
    );
}

#[test]
fn the_filter_keeps_the_prototypes_it_does_not_name() {
    let (_dir, mut session) = fixture_with(stacked(), |_| {});
    let cells = [[5, 5], [6, 5]];
    let found = plan(&session, &cells, Some(&["bush"])).unwrap();
    assert_eq!(
        found.removals,
        [
            removal([5, 5], 2, "bush", None),
            removal([6, 5], 0, "bush", Some("bush_1")),
        ]
    );
    let found = plan(&session, &cells, Some(&["bush", "marker"])).unwrap();
    assert_eq!(found.removals.len(), 4);
    // A filter that matches nothing on the tiles changes nothing.
    assert_eq!(
        plan(&session, &cells, Some(&["lamp"])),
        Err(RefusalCode::ChangeNone)
    );
    // A filter naming an ungranted prototype is refused, even when the
    // tiles hold one.
    let (code, message) = {
        let drawn = action(&session, &cells, Some(&["bush", "crate"]));
        refusal(&mut session, drawn)
    };
    assert_eq!(code, RefusalCode::GrantMissing);
    assert_eq!(
        message,
        "deletion capability refused: the catalog does not grant prototype 2 of the filter"
    );
    // Its shape: ordered, distinct, 1 to 64.
    for (protos, code) in [
        (vec!["marker", "bush"], RefusalCode::InputInvalid),
        (vec!["bush", "bush"], RefusalCode::InputInvalid),
        (Vec::new(), RefusalCode::InputBudget),
    ] {
        assert_eq!(
            {
                let drawn = action(&session, &cells, Some(&protos));
                refusal(&mut session, drawn)
            }
            .0,
            code
        );
    }
    let many: Vec<String> = (0..=MAXIMUM_FILTER_PROTOS)
        .map(|index| format!("p{index:03}"))
        .collect();
    let refused = session.dry_run(
        Action::RemoveObjects {
            plane: "main".into(),
            layer: 0,
            cells: cells.to_vec(),
            protos: Some(many),
            skip_layers: None,
            expected: revision(&session),
        },
        |_| (),
    );
    assert_eq!(refused.unwrap_err().code(), RefusalCode::InputBudget);
}

#[test]
fn the_summary_counts_inventory_uids_and_the_portals_and_anchors_of_cleared_tiles() {
    let (_dir, mut session) = fixture_with(stacked(), |_| {});
    let cells = [[5, 5], [6, 5], [7, 3]];
    let (_, notes) = {
        let drawn = action(&session, &cells, None);
        dry(&mut session, drawn)
    };
    assert_eq!(
        notes[0],
        "Removes 5 objects from 3 tiles: 2 bush, 2 marker, 1 stone. 3 inventory objects are deleted with them. Freed uids held_a, held_b, low_marker, 2 more; do not reuse them for other objects. Warning: anchor arrival, portal gate_east target a cleared tile; they will still target those tiles after the removal.",
    );
    assert_eq!(
        notes[1],
        "1 object on the covered tiles is not granted by the catalog and stays."
    );
    // Then the per-object warnings, by tile and index: the bush without a
    // uid is named by its prototype and tile, and its inventory's uids are
    // freed with it.
    let warnings: Vec<&String> = notes[2..].iter().collect();
    assert_eq!(
        warnings,
        [
            "Warning: the bush at (5, 5) holds 3 inventory objects; deleting it deletes them too.",
            "Uids held_a, held_b are removed with the object; do not reuse them for other objects.",
            "Uid low_marker is removed with the object; do not reuse it for other objects.",
            "Uid bush_1 is removed with the object; do not reuse it for other objects.",
            "Warning: anchor arrival, portal gate_east target this object's tile (7, 3); they will still target that tile after the deletion.",
            "Uid stone_1 is removed with the object; do not reuse it for other objects.",
        ]
    );
}

#[test]
fn a_portal_removed_with_the_area_is_not_counted_as_targeting_it() {
    // gate_east (7, 0) leads to anchor arrival (7, 3); removing both tiles
    // leaves only the anchor targeting a cleared tile.
    let (_dir, mut session) = fixture_with(stacked(), |_| {});
    let (_, notes) = {
        let drawn = action(&session, &[[7, 0], [7, 3]], None);
        dry(&mut session, drawn)
    };
    assert!(
        notes[0].ends_with(
            "Warning: anchor arrival targets a cleared tile; it will still target that tile after the removal."
        ),
        "{notes:?}"
    );
    // The per-object warnings agree: gate_east goes too, so stone_1's tile
    // is targeted by the anchor alone.
    assert_eq!(
        notes[1..],
        [
            "Uid gate_east is removed with the object; do not reuse it for other objects.",
            "Warning: anchor arrival targets this object's tile (7, 3); it will still target that tile after the deletion.",
            "Uid stone_1 is removed with the object; do not reuse it for other objects.",
        ]
    );
}

#[test]
fn objects_with_nothing_to_say_are_not_counted_toward_the_eight() {
    // Ten markers without a uid, inventory or dependents: the summary only,
    // and no closing line with nothing described before it.
    let plain: Vec<Value> = (0..10).map(|_| object(None, "marker", [8, 8])).collect();
    let (_dir, mut session) = fixture_with(plain, |_| {});
    let (_, notes) = {
        let drawn = action(&session, &[[8, 8]], None);
        dry(&mut session, drawn)
    };
    assert_eq!(notes, ["Removes 10 objects from 1 tile: 10 marker."]);
    // A bush with inventory at the bottom of the stack, removed ninth
    // after eight plain markers, is still described.
    let mut objects = vec![object(None, "bush", [8, 8])];
    objects[0]["inventory"] = json!([{"uid": "held_z", "proto": "marker"}]);
    objects.extend((0..8).map(|_| object(None, "marker", [8, 8])));
    let (_dir, mut session) = fixture_with(objects, |_| {});
    let (_, notes) = {
        let drawn = action(&session, &[[8, 8]], None);
        dry(&mut session, drawn)
    };
    assert_eq!(
        notes[1..],
        [
            "Warning: the bush at (8, 8) holds 1 inventory object; deleting it deletes them too.",
            "Uid held_z is removed with the object; do not reuse it for other objects.",
        ]
    );
}

#[test]
fn at_most_eight_objects_are_described_one_by_one() {
    let objects: Vec<Value> = (0..10)
        .map(|index| object(Some(&format!("m_{index}")), "marker", [8, 8]))
        .collect();
    let (_dir, mut session) = fixture_with(objects, |_| {});
    let (sealed, notes) = {
        let drawn = action(&session, &[[8, 8]], None);
        dry(&mut session, drawn)
    };
    let indices: Vec<usize> = removals_of(&sealed).iter().map(|r| r.index).collect();
    assert_eq!(indices, (0..10).rev().collect::<Vec<_>>());
    assert_eq!(
        notes[0],
        "Removes 10 objects from 1 tile: 10 marker. Freed uids m_9, m_8, m_7, 7 more; do not reuse them for other objects."
    );
    let described: Vec<&String> = notes
        .iter()
        .filter(|line| line.starts_with("Uid "))
        .collect();
    assert_eq!(described.len(), 8);
    assert_eq!(
        described[0],
        "Uid m_9 is removed with the object; do not reuse it for other objects."
    );
    assert_eq!(
        notes.last().unwrap(),
        "Further deletions are not described here."
    );
}

#[test]
fn the_cap_refuses_the_whole_action_and_never_cuts_it_short() {
    // 1,025 markers on 256 tiles, four or five a tile.
    let objects: Vec<Value> = (0..=MAXIMUM_REMOVED_OBJECTS)
        .map(|index| {
            let tile = i64::try_from(index % 256).unwrap();
            object(None, "marker", [tile % 16, tile / 16])
        })
        .collect();
    let (_dir, mut session) = fixture_with(objects, |_| {});
    let all: Vec<[i64; 2]> = (0..16).flat_map(|x| (0..16).map(move |y| [x, y])).collect();
    // The sample's four objects lie in the view too.
    let (code, message) = {
        let drawn = action(&session, &all, None);
        refusal(&mut session, drawn)
    };
    assert_eq!(code, RefusalCode::InputBudget);
    assert_eq!(
        message,
        "object removal refused: the covered tiles hold 1029 objects to remove, more than the 1024 one action removes; remove them in smaller areas"
    );
    assert_eq!(plan(&session, &all, None), Err(RefusalCode::InputBudget));
    // Narrowed by the filter to the sample's two gates, it goes through.
    let found = plan(&session, &all, Some(&["gate"])).unwrap();
    assert_eq!(found.removals.len(), 2);
    // Without tile (0, 0), which holds five markers, exactly the cap's
    // 1,024 objects are left, and they are removed.
    let cells: Vec<[i64; 2]> = all.iter().copied().filter(|&at| at != [0, 0]).collect();
    let found = plan(&session, &cells, None).unwrap();
    assert_eq!(found.removals.len(), MAXIMUM_REMOVED_OBJECTS);
    let (sealed, _) = {
        let drawn = action(&session, &cells, None);
        dry(&mut session, drawn)
    };
    assert_eq!(
        sealed["operations"].as_array().unwrap().len(),
        MAXIMUM_REMOVED_OBJECTS
    );
}

#[test]
fn refusals_come_in_the_stroke_view_grant_cap_change_order() {
    let objects: Vec<Value> = (0..=MAXIMUM_REMOVED_OBJECTS)
        .map(|_| object(None, "marker", [9, 9]))
        .collect();
    let (_dir, mut session) = fixture_with(objects, |_| {});
    let refused = |session: &mut Session, cells: &[[i64; 2]], protos: Option<&[&str]>| {
        let action = action(session, cells, protos);
        refusal(session, action).0
    };
    // Unordered and outside the view: the stroke rule first.
    assert_eq!(
        refused(&mut session, &[[40, 0], [9, 9]], Some(&["crate"])),
        RefusalCode::InputInvalid
    );
    assert_eq!(refused(&mut session, &[], None), RefusalCode::InputBudget);
    // Outside the view and an ungranted filter: the view.
    assert_eq!(
        refused(&mut session, &[[9, 9], [40, 0]], Some(&["crate"])),
        RefusalCode::ScopeOutsideView
    );
    // An ungranted filter over the cap: the grant.
    assert_eq!(
        refused(&mut session, &[[9, 9]], Some(&["crate", "marker"])),
        RefusalCode::GrantMissing
    );
    // The filter's order before each prototype's grant.
    assert_eq!(
        refused(&mut session, &[[9, 9]], Some(&["marker", "crate"])),
        RefusalCode::InputInvalid
    );
    // Over the cap: the cap, before anything else is looked at.
    assert_eq!(
        refused(&mut session, &[[9, 9]], None),
        RefusalCode::InputBudget
    );
    // Nothing to remove.
    assert_eq!(
        refused(&mut session, &[[9, 10]], None),
        RefusalCode::ChangeNone
    );
    // A stale revision is refused at preparation, after the rule.
    let stale = Action::RemoveObjects {
        plane: "main".into(),
        layer: 0,
        cells: vec![[3, 2]],
        protos: None,
        skip_layers: None,
        expected: [0; 32],
    };
    assert_eq!(refusal(&mut session, stale).0, RefusalCode::RevisionStale);
    // Another plane or layer is outside the view.
    for (plane, layer) in [("other", 0), ("main", 1)] {
        let other = Action::RemoveObjects {
            plane: plane.into(),
            layer,
            cells: vec![[3, 2]],
            protos: None,
            skip_layers: None,
            expected: revision(&session),
        };
        assert_eq!(
            refusal(&mut session, other).0,
            RefusalCode::ScopeOutsideView
        );
    }
}

/// A catalog that grants no object prototype refuses before the filter's
/// shape is looked at.
#[test]
fn no_object_grant_comes_before_the_filters_shape() {
    let (_dir, mut session) = fixture_with(stacked(), |root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["objects"] = json!([]);
        });
    });
    for protos in [vec!["marker", "bush"], Vec::new()] {
        let drawn = action(&session, &[[5, 5]], Some(&protos));
        assert_eq!(refusal(&mut session, drawn).0, RefusalCode::GrantMissing);
    }
}

#[test]
fn only_ungranted_objects_is_change_none_with_their_count() {
    let objects = vec![
        object(Some("crate_1"), "crate", [9, 9]),
        object(None, "crate", [9, 9]),
    ];
    let (_dir, mut session) = fixture_with(objects, |_| {});
    let (code, message) = {
        let drawn = action(&session, &[[9, 9]], None);
        refusal(&mut session, drawn)
    };
    assert_eq!(code, RefusalCode::ChangeNone);
    assert_eq!(
        message,
        "object removal changes nothing: the covered tiles hold no object to remove; 2 objects the catalog does not grant stay there"
    );
}

#[test]
fn a_catalog_that_grants_no_object_refuses_with_grant_missing() {
    let (_dir, mut session) = fixture_with(stacked(), |root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["objects"] = json!([]);
        });
    });
    let (code, message) = {
        let drawn = action(&session, &[[5, 5]], None);
        refusal(&mut session, drawn)
    };
    assert_eq!(code, RefusalCode::GrantMissing);
    assert_eq!(
        message,
        "deletion capability refused: the catalog grants no object prototype"
    );
}

#[test]
fn the_preview_and_the_dispatch_agree_and_replay_is_byte_identical() {
    let (dir, mut session) = fixture_with(stacked(), |_| {});
    let mut other = open(dir.path());
    for (cells, protos) in [
        (vec![[5, 5], [6, 5], [7, 3]], None),
        (vec![[0, 3], [3, 2], [5, 5]], Some(vec!["gate", "marker"])),
        (vec![[1, 4]], None),
    ] {
        let protos: Option<Vec<&str>> = protos;
        let found = plan(&session, &cells, protos.as_deref()).unwrap();
        let drawn = action(&session, &cells, protos.as_deref());
        let (sealed, _) = dry(&mut session, drawn.clone());
        assert_eq!(removals_of(&sealed), found.removals);
        let text = session
            .dry_run(drawn.clone(), |prepared| {
                prepared.change.sealed().to_owned()
            })
            .unwrap();
        let again = other
            .dry_run(drawn, |prepared| prepared.change.sealed().to_owned())
            .unwrap();
        assert_eq!(text, again);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_published_removal_undoes_and_redoes_in_one_step_byte_for_byte() {
    let (dir, mut session) = fixture_with(stacked(), |_| {});
    let mut records = Records::default();
    let original = fs::read(dir.path().join(CHUNK)).unwrap();
    let cells = [[5, 5], [6, 5], [7, 3]];
    session
        .dispatch(action(&session, &cells, None), &mut records)
        .unwrap();
    assert_eq!(
        stack(&session, [5, 5]),
        [("crate".to_owned(), Some("crate_1".to_owned()))]
    );
    assert!(stack(&session, [6, 5]).is_empty());
    assert!(session.world().object("held_b").is_none());
    assert_eq!(session.history().depths(), (1, 0));
    assert!(session.notes()[0].starts_with("Removes 5 objects from 3 tiles"));
    let published = fs::read(dir.path().join(CHUNK)).unwrap();
    let after = revision(&session);
    session.dispatch(Action::Undo, &mut records).unwrap();
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), original);
    assert_eq!(stack(&session, [5, 5]).len(), 4);
    session.dispatch(Action::Redo, &mut records).unwrap();
    assert_eq!(revision(&session), after);
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), published);
    assert_eq!(records.0.len(), 3);
    let steps = session.applied_steps();
    let step = steps.last().unwrap();
    assert!(matches!(
        step.origin.as_ref().unwrap().action(),
        Action::RemoveObjects { protos: None, .. }
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn removing_every_object_of_a_chunk_keeps_it_while_it_holds_ground() {
    let (dir, mut session) = fixture_with(Vec::new(), |_| {});
    let mut records = Records::default();
    let all: Vec<[i64; 2]> = (0..16).flat_map(|x| (0..16).map(move |y| [x, y])).collect();
    session
        .dispatch(action(&session, &all, None), &mut records)
        .unwrap();
    assert!(
        session.world().planes()["main"].chunks[&(0, 0, 0)]
            .objects
            .is_empty()
    );
    assert!(dir.path().join(CHUNK).exists());
    session.dispatch(Action::Undo, &mut records).unwrap();
    assert_eq!(
        session.world().planes()["main"].chunks[&(0, 0, 0)]
            .objects
            .len(),
        4
    );
}

// The cap's measurement (decisions/0018-remove-objects.md, "The cap").

/// Whether World plans the transaction `text` on `document` within `work`
/// bytes of work and passes its undo check within them, as History
/// prepares it.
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

/// The least work budget, to `step` bytes, within which `text` fits
/// ([`fits_within`]).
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

/// Chunk `0_0` holding `count` small objects with uids on the 256 tiles
/// from (0, 0) to (15, 15), the sample's four and markers, up to five a
/// tile, padded with markers from row 31 up, which no measured action
/// covers, whose custom data brings the file to just under `bytes`, each
/// string at most `line` bytes. The view becomes the whole chunk.
fn worst_chunk(root: &Path, count: usize, bytes: usize, line: usize) {
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["view"]["bounds"] = json!([0, 0, 32, 32]);
    });
    let path = root.join(CHUNK);
    let mut chunk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let objects = chunk["objects"].as_array_mut().unwrap();
    // The sample's four objects lie on those tiles too.
    for index in 0..count.saturating_sub(4) {
        let tile = i64::try_from(index % 256).unwrap();
        objects.push(
            json!({"uid": format!("w_{index:05}"), "at": [tile % 16, tile / 16],
            "proto": "marker", "layer": "item"}),
        );
    }
    let size = serde_json::to_vec_pretty(&chunk).unwrap().len();
    let mut left = bytes.saturating_sub(size + 256);
    let mut x = 0;
    while left > 200 {
        let label = (left - 200).min(line - 64);
        chunk["objects"]
            .as_array_mut()
            .unwrap()
            .push(json!({"at": [x % 32, 31 - x / 32], "proto": "marker",
            "layer": "item", "custom": {"example.org/pad": "x".repeat(label)}}));
        left = left.saturating_sub(label + 200);
        x += 1;
    }
    let text = serde_json::to_vec_pretty(&chunk).unwrap();
    assert!(text.len() < bytes, "{} >= {bytes}", text.len());
    fs::write(path, text).unwrap();
}

/// The cap's worst case in an editor session: a chunk file just under the
/// editor's per-document bound (1 MiB, every session the desktop and the
/// sandbox open) from which a full 1,024 objects are removed. It is
/// accepted, and fits within half of World's work limit, undo check
/// included; one object more is refused whole.
#[test]
fn the_measured_worst_case_fits_with_margin_and_one_more_is_refused() {
    let bound = tilewright_editor_document::prototype_load_options()
        .limits
        .max_input_bytes;
    let cells: Vec<[i64; 2]> = (0..16).flat_map(|x| (0..16).map(move |y| [x, y])).collect();
    for count in [MAXIMUM_REMOVED_OBJECTS, MAXIMUM_REMOVED_OBJECTS + 1] {
        let dir = tempfile::tempdir().unwrap();
        copy_tree(&fixture_world("prototype-neutral"), dir.path());
        worst_chunk(dir.path(), count, bound, bound);
        assert!(fs::metadata(dir.path().join(CHUNK)).unwrap().len() > 1_040_000);
        let document = WorldDocument::open_prototype(dir.path()).unwrap();
        let mut session = open_with(dir.path(), document.clone());
        let drawn = action(&session, &cells, None);
        if count == MAXIMUM_REMOVED_OBJECTS {
            let text = session
                .dry_run(drawn, |prepared| prepared.change.sealed().to_owned())
                .unwrap_or_else(|error| panic!("{} {error}", error.code()));
            assert!(fits_within(
                &document,
                &text,
                tilewright_edit::limits::WORK / 2
            ));
        } else {
            let (code, message) = refusal(&mut session, drawn);
            assert_eq!(code, RefusalCode::InputBudget);
            assert!(message.contains("hold 1025 objects to remove"), "{message}");
        }
    }
}

/// Measures the work of the largest removal against chunk files at the
/// editor's per-document bound (1 MiB), and of a few removals from a chunk
/// at World's own 64 MiB document limit. Prints the numbers the ADR
/// records. Slow: run it with `--ignored --nocapture` in a release build
/// of the dependencies, as the workspace's dev profile has.
#[test]
#[ignore = "measurement for decisions/0018-remove-objects.md; slow"]
fn measure_the_cap() {
    // The editor's own load budget: every session the desktop and the
    // sandbox (and so the MCP server) open.
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    let bound = tilewright_editor_document::prototype_load_options()
        .limits
        .max_input_bytes;
    worst_chunk(dir.path(), MAXIMUM_REMOVED_OBJECTS, bound, bound);
    let file = fs::metadata(dir.path().join(CHUNK)).unwrap().len();
    let document = WorldDocument::open_prototype(dir.path()).unwrap();
    let mut session = open_with(dir.path(), document.clone());
    let cells: Vec<[i64; 2]> = (0..16).flat_map(|x| (0..16).map(move |y| [x, y])).collect();
    let started = std::time::Instant::now();
    let text = session
        .dry_run(action(&session, &cells, None), |prepared| {
            prepared.change.sealed().to_owned()
        })
        .unwrap_or_else(|error| panic!("{} {error}", error.code()));
    let elapsed = started.elapsed();
    let work = least_work(&document, &text, 1 << 20);
    let tenths = work * 1000 / tilewright_edit::limits::WORK;
    println!(
        "editor bound: chunk {file} bytes, {MAXIMUM_REMOVED_OBJECTS} removals, dry run {elapsed:?}, least work {work} bytes ({}.{}% of {})",
        tenths / 10,
        tenths % 10,
        tilewright_edit::limits::WORK
    );

    // World's own document limit, with World's default load options.
    for count in [4usize, 8, 16] {
        let dir = tempfile::tempdir().unwrap();
        copy_tree(&fixture_world("prototype-neutral"), dir.path());
        let limit = tilewright_jsonc::Limits::default().max_input_bytes;
        worst_chunk(dir.path(), count, limit, 1_000_000);
        let file = fs::metadata(dir.path().join(CHUNK)).unwrap().len();
        let document = WorldDocument::open(dir.path()).unwrap();
        let mut session = open_with(dir.path(), document.clone());
        let started = std::time::Instant::now();
        let text = session
            .dry_run(action(&session, &cells, None), |prepared| {
                prepared.change.sealed().to_owned()
            })
            .unwrap_or_else(|error| panic!("{} {error}", error.code()));
        let elapsed = started.elapsed();
        let work = least_work(&document, &text, 8 << 20);
        println!(
            "world limit: chunk {file} bytes, {count} removals, dry run {elapsed:?}, least work {work} bytes"
        );
    }
}

/// Every note of a mixed removal, pinned: objects with and without a uid,
/// inventory, a portal removed with the area and one that stays, anchors,
/// several dependents of one tile, an ungranted object, and a single
/// `remove` by uid. Pinned from the output before the warnings' one-pass
/// rewrite, which must not change a byte.
#[test]
fn the_notes_of_a_mixed_removal_are_pinned() {
    let mut objects = stacked();
    objects.push(
        json!({"uid": "gate_south", "at": [2, 9], "proto": "gate", "layer": "item",
        "portal": {"layer": 0, "at": [6, 5]}}),
    );
    objects.push(json!({"at": [3, 9], "proto": "gate", "layer": "item",
        "portal": {"layer": 0, "at": [6, 5]}}));
    objects.push(
        json!({"uid": "gate_inner", "at": [6, 5], "proto": "gate", "layer": "item",
        "portal": {"layer": 0, "at": [5, 5]}}),
    );
    let (_dir, mut session) = fixture_with(objects, |_| {});
    let (_, notes) = {
        let drawn = action(&session, &[[5, 5], [6, 5], [7, 0], [7, 3]], None);
        dry(&mut session, drawn)
    };
    assert_eq!(
        notes,
        [
            "Removes 7 objects from 4 tiles: 2 bush, 2 gate, 2 marker, 1 stone. 3 inventory objects are deleted with them. Freed uids held_a, held_b, low_marker, 4 more; do not reuse them for other objects. Warning: anchor arrival, portal gate_south, an unnamed portal target a cleared tile; they will still target those tiles after the removal.",
            "1 object on the covered tiles is not granted by the catalog and stays.",
            "Warning: the bush at (5, 5) holds 3 inventory objects; deleting it deletes them too.",
            "Uids held_a, held_b are removed with the object; do not reuse them for other objects.",
            "Uid low_marker is removed with the object; do not reuse it for other objects.",
            "Warning: portal gate_south, an unnamed portal target this object's tile (6, 5); they will still target that tile after the deletion.",
            "Uid gate_inner is removed with the object; do not reuse it for other objects.",
            "Warning: portal gate_south, an unnamed portal target this object's tile (6, 5); they will still target that tile after the deletion.",
            "Uid bush_1 is removed with the object; do not reuse it for other objects.",
            "Uid gate_east is removed with the object; do not reuse it for other objects.",
            "Warning: anchor arrival targets this object's tile (7, 3); it will still target that tile after the deletion.",
            "Uid stone_1 is removed with the object; do not reuse it for other objects.",
        ]
    );
    let (_, single) = {
        let drawn = Action::Remove {
            uid: "stone_1".into(),
            expected: revision(&session),
        };
        dry(&mut session, drawn)
    };
    assert_eq!(
        single,
        [
            "Warning: anchor arrival, portal gate_east target this object's tile (7, 3); they will still target that tile after the deletion.",
            "Uid stone_1 is removed with the object; do not reuse it for other objects.",
        ]
    );
}

/// The sample with a fourth render layer, `sys`, and the stone on (7, 3)
/// moved to it.
fn with_sys(root: &Path) {
    edit_json(root, "profile/profile.jsonc", |profile| {
        profile["render_layers"]
            .as_array_mut()
            .unwrap()
            .push("sys".into());
    });
    edit_json(root, CHUNK, |chunk| {
        for object in chunk["objects"].as_array_mut().unwrap() {
            if object["uid"] == "stone_1" {
                object["layer"] = "sys".into();
            }
        }
    });
}

fn skipping(session: &Session, cells: &[[i64; 2]], skip: &[&str]) -> Action {
    let Action::RemoveObjects {
        plane,
        layer,
        cells,
        protos,
        expected,
        ..
    } = action(session, cells, None)
    else {
        unreachable!()
    };
    Action::RemoveObjects {
        plane,
        layer,
        cells,
        protos,
        skip_layers: Some(skip.iter().map(|&layer| layer.to_owned()).collect()),
        expected,
    }
}

#[test]
fn skipped_layers_are_read_strictly_and_their_objects_stay() {
    let (_dir, mut session) = fixture_with(stacked(), with_sys);
    let many: Vec<String> = (0..=tilewright_editor_ui::remove_objects::MAXIMUM_SKIP_LAYERS)
        .map(|index| format!("l{index:03}"))
        .collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    for (skip, code, words) in [
        (
            &[][..],
            RefusalCode::InputBudget,
            "skipped layers name 1 to 64",
        ),
        (
            &many[..],
            RefusalCode::InputBudget,
            "skipped layers name 1 to 64",
        ),
        (
            &["sys", "item"][..],
            RefusalCode::InputInvalid,
            "distinct and ordered",
        ),
        (
            &["item", "item"][..],
            RefusalCode::InputInvalid,
            "distinct and ordered",
        ),
        (
            &["item", "zz"][..],
            RefusalCode::TargetUnknown,
            "skipped layer 2 is not a render layer of the profile",
        ),
    ] {
        let skipped = skipping(&session, &[[7, 3]], skip);
        let (found, message) = refusal(&mut session, skipped);
        assert_eq!(found, code, "{skip:?}");
        assert!(message.contains(words), "{skip:?}: {message}");
    }
    // The stone on sys stays and is counted; the bush on (6, 5) goes.
    let skipped = skipping(&session, &[[6, 5], [7, 3]], &["sys"]);
    let (sealed, notes) = dry(&mut session, skipped);
    assert_eq!(
        removals_of(&sealed),
        [removal([6, 5], 0, "bush", Some("bush_1"))]
    );
    assert!(
        notes
            .iter()
            .any(|note| note == "1 object on a skipped layer stays: skip_layers names its layer."),
        "{notes:?}"
    );
    let found = session
        .remove_objects_changes(
            "main",
            0,
            &[[6, 5], [7, 3]],
            (None, Some(&["sys".to_owned()])),
            revision(&session),
        )
        .unwrap();
    assert_eq!((found.removals.len(), found.hidden), (1, 1));
    // A skip that leaves nothing to remove is change.none, saying so.
    let skipped = skipping(&session, &[[7, 3]], &["sys"]);
    let (code, message) = refusal(&mut session, skipped);
    assert_eq!(code, RefusalCode::ChangeNone);
    assert!(
        message.ends_with("; 1 object on a skipped layer stays"),
        "{message}"
    );
}
