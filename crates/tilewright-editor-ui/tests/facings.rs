// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Facings in Place mode (ADR 0022): R turns the next placement's facing
//! while a prototype with a catalog `facing` is chosen, and the placement
//! writes it with the insert, in one step that one Undo takes back. The
//! world is a temporary copy of the MIT neutral sample with an object field
//! `facing` (`n`, `e`, `s`, `w`) and a `facing` member on `marker`, whose
//! art is the sample's own resources.
use serde_json::{Value, json};
use std::{fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewLimits, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::{
    Action, SelectionKey, Session,
    tools::{ToolMode, ToolState},
    uid::SeededUidSource,
};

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

/// The sample with the `facing` field and member; `grant` holds members
/// set on the marker's grant.
#[allow(clippy::needless_pass_by_value)]
fn fixture(member: Value, grant: Option<Value>) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    edit_json(dir.path(), "profile/schema/object.jsonc", |schema| {
        schema["fields"]["facing"] = json!({"type": "string", "values": ["n", "e", "s", "w"]});
    });
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        for entry in catalog["prototypes"].as_array_mut().unwrap() {
            if entry["proto"] == "marker" {
                entry["facing"] = member.clone();
            }
        }
        if let Some(members) = &grant {
            for grant in catalog["editing"]["objects"].as_array_mut().unwrap() {
                if grant["proto"] == "marker" {
                    for (key, value) in members.as_object().unwrap() {
                        grant[key] = value.clone();
                    }
                }
            }
        }
    });
    let document = WorldDocument::open(dir.path()).unwrap();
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
fn member() -> Value {
    json!({"field": "facing", "resources": {"n": "marker", "e": "stone", "s": "bush"},
        "order": ["n", "e", "s", "w"]})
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
/// Dispatches placement `action` and gives the new object's uid.
fn placed(session: &mut Session, action: Action, records: &mut Records) -> String {
    let uids = |session: &Session| -> std::collections::BTreeSet<String> {
        session
            .world()
            .planes()
            .values()
            .flat_map(|plane| plane.chunks.values())
            .flat_map(|chunk| chunk.objects.iter())
            .filter_map(|object| object.uid.clone())
            .collect()
    };
    let before = uids(session);
    session.dispatch(action, records).unwrap();
    let mut added: Vec<String> = uids(session).difference(&before).cloned().collect();
    assert_eq!(added.len(), 1);
    added.remove(0)
}
/// The facing field of the object `uid`, if it has one.
fn facing_of(session: &Session, uid: &str) -> Option<String> {
    session
        .world()
        .object(uid)?
        .fields
        .iter()
        .find(|(name, _)| name == "facing")
        .map(|(_, value)| match value {
            tilewright_source::FieldValue::String(text) => text.clone(),
            other => panic!("{other:?}"),
        })
}

#[test]
fn r_turns_the_next_facing_clockwise_and_a_click_places_it_in_one_step() {
    let (_dir, mut session) = fixture(member(), None);
    let catalog = session.catalog().clone();
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Place);
    // No facing until a prototype with one is chosen.
    assert!(tools.facing_choice(&catalog).is_none());
    assert!(tools.turn_facing(&catalog).is_err());
    tools.choose_placement(&catalog, "stone").unwrap();
    assert!(tools.facing_choice(&catalog).is_none());
    tools.choose_placement(&catalog, "marker").unwrap();
    assert_eq!(tools.facing_choice(&catalog), Some("n"));
    // Clockwise through `order`, unmapped `w` included, then around.
    for expected in ["e", "s", "w", "n", "e"] {
        tools.turn_facing(&catalog).unwrap();
        assert_eq!(tools.facing_choice(&catalog), Some(expected));
    }
    // Choosing the same prototype again keeps the facing; another resets.
    tools.choose_placement(&catalog, "marker").unwrap();
    assert_eq!(tools.facing_choice(&catalog), Some("e"));
    // A stamp or Erase objects hides it; R does not turn it then.
    tools.choose_erase_objects(&catalog).unwrap();
    assert!(tools.facing_choice(&catalog).is_none());
    assert!(tools.turn_facing(&catalog).is_err());
    tools.choose_placement(&catalog, "marker").unwrap();
    assert_eq!(tools.facing_choice(&catalog), Some("e"));

    // Publication is checked on Linux only; other platforms refuse it.
    if !cfg!(target_os = "linux") {
        return;
    }
    let revision = session.history().document().revision();
    let action = tools
        .place_action(&catalog, &cell(6, 1), revision, false)
        .unwrap();
    let Action::Place { facing, .. } = &action else {
        panic!("not a placement");
    };
    assert_eq!(facing.as_deref(), Some("e"));
    let depths = session.history().depths();
    let mut records = Records::default();
    let uid = placed(&mut session, action, &mut records);
    assert_eq!(facing_of(&session, &uid).as_deref(), Some("e"));
    // One step: one record, one undo depth more; one Undo removes the
    // object, and Redo brings it back with its facing.
    assert_eq!(records.0.len(), 1);
    assert_eq!(session.history().depths().0, depths.0 + 1);
    session.dispatch(Action::Undo, &mut records).unwrap();
    assert!(session.world().object(&uid).is_none());
    assert_eq!(session.history().depths().0, depths.0);
    session.dispatch(Action::Redo, &mut records).unwrap();
    assert_eq!(facing_of(&session, &uid).as_deref(), Some("e"));
}

#[test]
fn the_facing_replaces_a_default_and_is_refused_where_not_offered() {
    // The grant's default starts the choice when the member offers it.
    let (_dir, mut session) = fixture(
        member(),
        Some(json!({"defaults": {"facing": "s", "label": "Marker"}})),
    );
    let catalog = session.catalog().clone();
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Place);
    tools.choose_placement(&catalog, "marker").unwrap();
    assert_eq!(tools.facing_choice(&catalog), Some("s"));
    tools.turn_facing(&catalog).unwrap();
    assert_eq!(tools.facing_choice(&catalog), Some("w"));
    // Publication is checked on Linux only; other platforms refuse it.
    if !cfg!(target_os = "linux") {
        return;
    }
    let revision = session.history().document().revision();
    let action = tools
        .place_action(&catalog, &cell(5, 2), revision, false)
        .unwrap();
    let mut records = Records::default();
    let uid = placed(&mut session, action, &mut records);
    assert_eq!(facing_of(&session, &uid).as_deref(), Some("w"));
    let object = session.world().object(&uid).unwrap();
    let names: Vec<&str> = object
        .fields
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert!(names.contains(&"label"), "{names:?}");

    // A value the member does not offer, or a facing for a prototype
    // without a member, is refused before anything is prepared.
    for (proto, value) in [("marker", "up"), ("stone", "n")] {
        let error = session
            .dispatch(
                Action::Place {
                    plane: "main".into(),
                    layer: 0,
                    x: 4,
                    y: 4,
                    proto: proto.into(),
                    facing: Some(value.into()),
                    look: None,
                    expected: session.history().document().revision(),
                },
                &mut records,
            )
            .unwrap_err();
        assert!(
            error.to_string().contains("facing does not offer"),
            "{proto} {value}: {error}"
        );
        assert!(session.history().pending().is_none());
    }

    // Without `order`, R steps through the mapped values in byte order.
    let (_dir, session) = fixture(
        json!({"field": "facing", "resources": {"s": "bush", "e": "stone"}}),
        None,
    );
    let catalog = session.catalog().clone();
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Place);
    tools.choose_placement(&catalog, "marker").unwrap();
    assert_eq!(tools.facing_choice(&catalog), Some("e"));
    tools.turn_facing(&catalog).unwrap();
    assert_eq!(tools.facing_choice(&catalog), Some("s"));
    tools.turn_facing(&catalog).unwrap();
    assert_eq!(tools.facing_choice(&catalog), Some("e"));
}

#[test]
fn turning_an_existing_object_is_the_field_edit() {
    // The facing field is an ordinary profile field: a grant that lists it
    // turns a placed object with SetField, one step like any field edit.
    // Publication is checked on Linux only; other platforms refuse it.
    if !cfg!(target_os = "linux") {
        return;
    }
    let (_dir, mut session) = fixture(member(), Some(json!({"fields": ["label", "facing"]})));
    let catalog = session.catalog().clone();
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Place);
    tools.choose_placement(&catalog, "marker").unwrap();
    let revision = session.history().document().revision();
    let action = tools
        .place_action(&catalog, &cell(3, 3), revision, false)
        .unwrap();
    let mut records = Records::default();
    let uid = placed(&mut session, action, &mut records);
    assert_eq!(facing_of(&session, &uid).as_deref(), Some("n"));
    let depths = session.history().depths();
    let edit = Action::SetField {
        uid: uid.clone(),
        field: "facing".into(),
        value: json!("e"),
        expected: session.history().document().revision(),
    };
    session.dispatch(edit, &mut records).unwrap();
    assert_eq!(facing_of(&session, &uid).as_deref(), Some("e"));
    assert_eq!(session.history().depths().0, depths.0 + 1);
    session.dispatch(Action::Undo, &mut records).unwrap();
    assert_eq!(facing_of(&session, &uid).as_deref(), Some("n"));
    // A value outside the field's values is refused by World.
    let bad = Action::SetField {
        uid: uid.clone(),
        field: "facing".into(),
        value: json!("up"),
        expected: session.history().document().revision(),
    };
    assert!(session.dispatch(bad, &mut records).is_err());
}

#[test]
fn a_facing_the_reloaded_catalog_no_longer_offers_falls_back() {
    let (_dir, first) = fixture(member(), None);
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Place);
    tools.choose_placement(first.catalog(), "marker").unwrap();
    for _ in 0..3 {
        tools.turn_facing(first.catalog()).unwrap();
    }
    assert_eq!(tools.facing_choice(first.catalog()), Some("w"));
    // The same session state under a catalog whose member has no `w`.
    let (_dir, second) = fixture(
        json!({"field": "facing", "resources": {"s": "bush", "e": "stone"}}),
        None,
    );
    let catalog = second.catalog();
    assert_eq!(tools.facing_choice(catalog), Some("e"));
    let revision = second.history().document().revision();
    let Action::Place { facing, .. } = tools
        .place_action(catalog, &cell(2, 2), revision, false)
        .unwrap()
    else {
        panic!("not a placement");
    };
    assert_eq!(facing.as_deref(), Some("e"));
    tools.turn_facing(catalog).unwrap();
    assert_eq!(tools.facing_choice(catalog), Some("s"));
}

#[test]
fn the_grant_default_starts_the_facing_even_outside_the_order() {
    // `s` has art but is not in the two-value order: the member names it,
    // so the grant's default starts the choice.
    let (_dir, session) = fixture(
        json!({"field": "facing", "resources": {"n": "marker", "e": "stone", "s": "bush"},
            "order": ["n", "e"]}),
        Some(json!({"defaults": {"facing": "s"}})),
    );
    let catalog = session.catalog();
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Place);
    tools.choose_placement(catalog, "marker").unwrap();
    assert_eq!(tools.facing_choice(catalog), Some("s"));
    let revision = session.history().document().revision();
    let Action::Place { facing, .. } = tools
        .place_action(catalog, &cell(2, 2), revision, false)
        .unwrap()
    else {
        panic!("not a placement");
    };
    assert_eq!(facing.as_deref(), Some("s"));
    // R then steps into the order from its start.
    tools.turn_facing(catalog).unwrap();
    assert_eq!(tools.facing_choice(catalog), Some("n"));
}
