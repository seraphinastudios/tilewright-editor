// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Looks (ADR 0025): the choice of the next placement's look in Place mode,
//! the placement that writes it, stamps and copies that carry it, and the
//! edit that changes a placed object's look. The world is a temporary copy of the MIT neutral sample
//! whose `marker` has the variants `new` and `old` and the mixes `default`
//! (both) and `ruin` (`old` alone).
use serde_json::{Value, json};
use std::{fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewLimits, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::{
    Action, RefusalCode, SelectionKey, Session,
    inspector::{Inspector, inspect},
    look_words, placed_object,
    tools::{ToolMode, ToolState, looks},
    uid::SeededUidSource,
};
use tilewright_source::{FieldValue, VariantChoice};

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

fn session(root: &Path) -> Session {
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
    session
}
fn fixture() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    edit_json(dir.path(), "profile/schema/object.jsonc", |schema| {
        schema["fields"]["size"] = json!({"type": "integer", "min": 0, "max": 9});
    });
    edit_json(dir.path(), "defs/proto/marker.jsonc", |definition| {
        definition["variants"] = json!({"new": {"size": 1}, "old": {"size": 3}});
        definition["mixes"] = json!({
            "default": {"seed": 1, "of": [
                {"variant": "new", "weight": 1}, {"variant": "old", "weight": 1}]},
            "ruin": {"seed": 1, "of": [{"variant": "old", "weight": 1}]}
        });
    });
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        for entry in catalog["prototypes"].as_array_mut().unwrap() {
            if entry["proto"] == "marker" {
                entry["variants"] = json!({"resources": {"new": "marker", "old": "stone"}});
            }
        }
    });
    let session = session(dir.path());
    (dir, session)
}
#[allow(clippy::unnecessary_wraps)] // As every look is given.
fn mix(id: &str) -> Option<VariantChoice> {
    Some(VariantChoice::Mix(id.into()))
}
#[allow(clippy::unnecessary_wraps)] // As every look is given.
fn always(id: &str) -> Option<VariantChoice> {
    Some(VariantChoice::Variant(id.into()))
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
/// A mix of directions faces each object its own way; R turns them all one
/// way, and a full round leaves it to the look again.
#[test]
fn a_look_that_sets_the_facing_keeps_it_until_somebody_turns_the_object() {
    let (dir, _) = fixture();
    edit_json(dir.path(), "profile/schema/object.jsonc", |schema| {
        schema["fields"]["facing"] = json!({"type": "string", "values": ["n", "e", "s"]});
    });
    edit_json(dir.path(), "defs/proto/marker.jsonc", |definition| {
        definition["variants"] = json!({
            "new": {"facing": "e"}, "old": {"facing": "s"}, "plain": {"size": 3}});
    });
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        for entry in catalog["prototypes"].as_array_mut().unwrap() {
            if entry["proto"] == "marker" {
                entry.as_object_mut().unwrap().remove("variants");
                entry["facing"] = json!({"field": "facing", "order": ["n", "e", "s"],
                    "resources": {"n": "marker", "e": "stone", "s": "bush"}});
            }
        }
    });
    let mut session = session(dir.path());
    let catalog = session.catalog().clone();
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Place);
    tools.choose_placement(&catalog, "marker").unwrap();
    let facing = |tools: &ToolState, at: [i64; 2]| {
        let action = tools.place_action(&catalog, &cell(at[0], at[1]), [0; 32], false);
        let Action::Place { facing, .. } = action.unwrap() else {
            panic!("not a placement");
        };
        facing
    };
    assert!(tools.facing_from_look(&catalog));
    for turned in [Some("n"), Some("e"), Some("s"), None] {
        tools.turn_facing(&catalog).unwrap();
        assert_eq!(facing(&tools, [2, 3]).as_deref(), turned);
        // The object that is previewed has it too.
        let action = tools.place_action(&catalog, &cell(2, 3), [0; 32], false);
        let (ghost, _) = placed_object(&catalog, &action.unwrap()).unwrap();
        let own = ghost.fields.iter().find(|(name, _)| name == "facing");
        let expected = turned.map(|value| FieldValue::String(value.into()));
        assert_eq!(own.map(|(_, value)| value), expected.as_ref());
    }
    // A look without a facing gets the initial one, as without looks.
    tools.choose_look(session.world(), always("plain")).unwrap();
    assert_eq!(facing(&tools, [2, 3]).as_deref(), Some("n"));
    for turned in ["e", "s", "n"] {
        tools.turn_facing(&catalog).unwrap();
        assert_eq!(facing(&tools, [2, 3]).as_deref(), Some(turned));
    }
    tools.choose_placement(&catalog, "stone").unwrap();
    tools.choose_placement(&catalog, "marker").unwrap();
    // A default of the grant is written, so it is what the row says too.
    let (granted, _) = fixture();
    for path in [
        "profile/schema/object.jsonc",
        "defs/proto/marker.jsonc",
        "preview.jsonc",
    ] {
        std::fs::copy(dir.path().join(path), granted.path().join(path)).unwrap();
    }
    edit_json(granted.path(), "preview.jsonc", |catalog| {
        for grant in catalog["editing"]["objects"].as_array_mut().unwrap() {
            if grant["proto"] == "marker" {
                grant["defaults"] = json!({"facing": "s"});
            }
        }
    });
    let other = self::session(granted.path());
    let mut second = ToolState::default();
    second.set_mode(ToolMode::Place);
    second.choose_placement(other.catalog(), "marker").unwrap();
    assert!(!second.facing_from_look(other.catalog()));
    assert_eq!(second.facing_choice(other.catalog()), Some("s"));
    // Publication is checked on Linux only; other platforms refuse it.
    if !cfg!(target_os = "linux") {
        return;
    }
    let mut records = Records::default();
    let mut seen = std::collections::BTreeSet::new();
    for x in 0..6 {
        let revision = session.history().document().revision();
        let action = tools
            .place_action(&catalog, &cell(x, 3), revision, false)
            .unwrap();
        let uid = placed(&mut session, action, &mut records);
        let world = session.world();
        let object = world.object(&uid).unwrap();
        assert!(object.fields.iter().all(|(name, _)| name != "facing"));
        seen.insert(world.object_variant(object, 0, [x, 3]).unwrap().id.clone());
    }
    assert_eq!(seen.len(), 2);
}
/// World wants a required field on the object itself, whatever its variant
/// sets: a placement then writes the initial facing, and is not refused.
#[test]
fn a_required_facing_is_written_whatever_the_look_sets() {
    let (dir, _) = fixture();
    edit_json(dir.path(), "profile/schema/object.jsonc", |schema| {
        schema["fields"]["facing"] =
            json!({"type": "string", "values": ["n", "e"], "required": true});
    });
    for path in ["0_0", "-1_0"].map(|chunk| format!("planes/main/layers/0/{chunk}.jsonc")) {
        edit_json(dir.path(), &path, |chunk| {
            for object in chunk["objects"].as_array_mut().into_iter().flatten() {
                object["fields"]["facing"] = json!("e");
            }
        });
    }
    edit_json(dir.path(), "defs/proto/marker.jsonc", |definition| {
        definition["variants"] = json!({
            "new": {"facing": "e"}, "old": {"facing": "e"}, "plain": {"facing": "e"}});
    });
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        for entry in catalog["prototypes"].as_array_mut().unwrap() {
            if entry["proto"] == "marker" {
                entry.as_object_mut().unwrap().remove("variants");
                entry["facing"] = json!({"field": "facing", "order": ["n", "e"],
                    "resources": {"n": "marker", "e": "stone"}});
            }
        }
    });
    let mut session = session(dir.path());
    let catalog = session.catalog().clone();
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Place);
    tools.choose_placement(&catalog, "marker").unwrap();
    assert!(!tools.facing_from_look(&catalog));
    let revision = session.history().document().revision();
    let action = tools.place_action(&catalog, &cell(2, 3), revision, false);
    let action = action.unwrap();
    assert!(matches!(&action, Action::Place { facing: Some(facing), .. } if facing == "n"));
    // Publication is checked on Linux only; other platforms refuse it.
    if cfg!(target_os = "linux") {
        placed(&mut session, action, &mut Records::default());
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
fn look_of(session: &Session, uid: &str) -> Option<VariantChoice> {
    session.world().object(uid).unwrap().variant.clone()
}
fn set(session: &mut Session, uid: &str, look: Option<VariantChoice>) -> Result<(), String> {
    let expected = session.history().document().revision();
    let action = Action::SetLook {
        uid: uid.into(),
        look,
        expected,
    };
    session
        .dispatch(action, &mut Records::default())
        .map_err(|error| error.to_string())
}
/// The looks on the tiles `at`, one object each.
fn looks_at(session: &Session, at: &[[u16; 2]]) -> Vec<Option<VariantChoice>> {
    let objects = &session.world().planes()["main"].chunks[&(0, 0, 0)].objects;
    at.iter()
        .map(|at| {
            let mut found = objects.iter().filter(|object| object.at == Some(*at));
            let look = found.next().unwrap().variant.clone();
            assert!(found.next().is_none());
            look
        })
        .collect()
}
/// `uid`'s line in its chunk file.
fn stored(root: &Path, uid: &str) -> Value {
    let path = root.join("planes/main/layers/0/0_0.jsonc");
    let chunk: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let objects = chunk["objects"].as_array().unwrap();
    objects.iter().find(|o| o["uid"] == uid).unwrap().clone()
}

#[test]
fn the_looks_are_the_mixes_and_then_each_variant_for_good() {
    let (_dir, session) = fixture();
    let world = session.world();
    let all = looks(world, "marker");
    assert_eq!(all, [None, mix("ruin"), always("new"), always("old")]);
    let words: Vec<String> = all.iter().map(|look| look_words(look.as_ref())).collect();
    assert_eq!(
        words,
        ["mix default", "mix ruin", "always new", "always old"]
    );
    assert!(looks(world, "stone").is_empty());
}

#[test]
fn v_goes_through_the_looks_and_a_click_places_the_chosen_one() {
    let (dir, mut session) = fixture();
    let catalog = session.catalog().clone();
    let mut tools = ToolState::default();
    assert!(tools.look_choice(session.world()).is_none());
    tools.set_mode(ToolMode::Place);
    tools.choose_placement(&catalog, "stone").unwrap();
    // No variants, no look.
    assert!(tools.look_choice(session.world()).is_none());
    assert!(tools.next_look(session.world()).is_err());
    assert!(tools.choose_look(session.world(), always("old")).is_err());
    tools.choose_placement(&catalog, "marker").unwrap();
    for expected in [mix("ruin"), always("new"), always("old"), None] {
        tools.next_look(session.world()).unwrap();
        assert_eq!(tools.look_choice(session.world()), Some(expected.as_ref()));
    }
    assert!(tools.choose_look(session.world(), always("burnt")).is_err());
    tools.choose_look(session.world(), mix("ruin")).unwrap();
    // The same prototype again keeps it; another one starts over.
    tools.choose_placement(&catalog, "marker").unwrap();
    assert_eq!(
        tools.look_choice(session.world()),
        Some(mix("ruin").as_ref())
    );
    tools.choose_placement(&catalog, "stone").unwrap();
    tools.choose_placement(&catalog, "marker").unwrap();
    assert_eq!(tools.look_choice(session.world()), Some(None));
    // Publication is checked on Linux only; other platforms refuse it.
    if !cfg!(target_os = "linux") {
        return;
    }
    let mut records = Records::default();
    for (at, look, member) in [
        ([2, 3], None, None),
        ([3, 3], mix("ruin"), Some(("mix", "ruin"))),
        ([4, 3], always("new"), Some(("variant", "new"))),
    ] {
        tools.choose_look(session.world(), look.clone()).unwrap();
        let revision = session.history().document().revision();
        let action = tools
            .place_action(&catalog, &cell(at[0], at[1]), revision, false)
            .unwrap();
        // The preview's object has the variant the placed one gets.
        let (ghost, tile) = placed_object(&catalog, &action).unwrap();
        assert_eq!(tile, at);
        let seen = session
            .world()
            .object_variant(&ghost, 0, tile)
            .unwrap()
            .id
            .clone();
        let depth = session.history().depths().0;
        let uid = placed(&mut session, action, &mut records);
        assert_eq!(session.history().depths().0, depth + 1);
        assert_eq!(look_of(&session, &uid), look);
        let object = session.world().object(&uid).unwrap();
        assert_eq!(
            session.world().object_variant(object, 0, at).unwrap().id,
            seen
        );
        let line = stored(dir.path(), &uid);
        for name in ["mix", "variant"] {
            let expected = member.filter(|(member, _)| *member == name);
            assert_eq!(
                line.get(name).and_then(Value::as_str),
                expected.map(|m| m.1)
            );
        }
    }
    // A look the prototype lacks, or on one without variants.
    for (proto, look) in [("marker", mix("burnt")), ("stone", always("old"))] {
        let action = Action::Place {
            plane: "main".into(),
            layer: 0,
            x: 5,
            y: 3,
            proto: proto.into(),
            facing: None,
            look,
            expected: session.history().document().revision(),
        };
        let error = session.dispatch(action, &mut records).unwrap_err();
        assert!(error.to_string().contains("look refused"), "{error}");
    }
}

#[test]
fn a_placed_objects_look_changes_in_one_step_that_undo_takes_back() {
    // Publication is checked on Linux only; other platforms refuse it.
    if !cfg!(target_os = "linux") {
        return;
    }
    let (dir, mut session) = fixture();
    let before = stored(dir.path(), "marker_1");
    // Every change of member: none, a mix, another member, its value, none.
    let steps = [
        mix("ruin"),
        always("old"),
        always("new"),
        mix("default"),
        None,
    ];
    let mut last = None;
    for look in steps {
        let depth = session.history().depths().0;
        set(&mut session, "marker_1", look.clone()).unwrap();
        assert_eq!(look_of(&session, "marker_1"), look);
        assert_eq!(session.history().depths().0, depth + 1);
        session
            .dispatch(Action::Undo, &mut Records::default())
            .unwrap();
        assert_eq!(look_of(&session, "marker_1"), last);
        session
            .dispatch(Action::Redo, &mut Records::default())
            .unwrap();
        assert_eq!(look_of(&session, "marker_1"), look);
        last = look;
    }
    assert_eq!(stored(dir.path(), "marker_1"), before);

    // Refused, and nothing written: the look it has, one it lacks, a type
    // without variants and an unknown object.
    let gate = "gate_east";
    for (name, look, words) in [
        ("marker_1", None, "already mix default"),
        ("marker_1", always("burnt"), "no variant burnt"),
        ("marker_1", mix("burnt"), "no mix burnt"),
        (gate, always("old"), "has no variants"),
        ("nobody", None, "unknown UID"),
    ] {
        let error = set(&mut session, name, look).unwrap_err();
        assert!(error.contains(words), "{name}: {error}");
        assert!(session.history().pending().is_none());
    }
}

fn inspected(session: &Session) -> Inspector<'_> {
    inspect(
        session.world(),
        session.catalog(),
        session.selection(),
        session.generation(),
        session.history().document().revision(),
    )
}

#[test]
fn the_inspector_says_the_look_and_what_it_sets() {
    let (dir, mut first) = fixture();
    let select = |session: &mut Session, uid: &str| {
        let action = Action::Select {
            generation: session.generation(),
            key: SelectionKey::Object { uid: uid.into() },
        };
        session.dispatch(action, &mut Records::default()).unwrap();
    };
    select(&mut first, "marker_1");
    let shown = inspected(&first);
    let look = shown.look.unwrap();
    assert!(look.choice.is_none());
    let size = shown.rows.iter().find(|row| row.name == "size").unwrap();
    // The variant sets the size; the object does not.
    assert!(size.current.is_none());
    let expected = if look.variant == "old" { 3 } else { 1 };
    assert_eq!(size.from_variant, Some(&FieldValue::Integer(expected)));
    let mut tools = ToolState::default();
    assert!(!tools.look_list_open("marker_1"));
    tools.toggle_look_list(&shown).unwrap();
    assert!(tools.look_list_open("marker_1") && !tools.look_list_open("marker_2"));
    let action = tools.look_action(&shown, always("old"), false).unwrap();
    assert!(matches!(&action, Action::SetLook { uid, .. } if uid == "marker_1"));
    assert!(tools.look_action(&shown, None, true).is_err());
    tools.toggle_look_list(&shown).unwrap();
    assert!(!tools.look_list_open("marker_1"));
    // A type without variants has no look.
    select(&mut first, "gate_east");
    let shown = inspected(&first);
    assert!(shown.look.is_none());
    assert!(tools.toggle_look_list(&shown).is_err());
    assert!(tools.look_action(&shown, None, false).is_err());

    // Without the grant the look is shown and not changed.
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        let grants = catalog["editing"]["objects"].as_array_mut().unwrap();
        grants.retain(|grant| grant["proto"] != "marker");
    });
    let mut second = session(dir.path());
    select(&mut second, "marker_1");
    let shown = inspected(&second);
    assert!(shown.look.is_some());
    let refused = tools.look_action(&shown, always("old"), false).unwrap_err();
    assert!(refused.to_string().contains("does not allow"));
    let error = set(&mut second, "marker_1", always("old")).unwrap_err();
    assert!(error.contains("look editing refused"), "{error}");
}

/// A mix picks by layer too: an object above the ground layer is said to
/// have the look of its own layer.
#[test]
fn the_inspector_reads_the_look_on_the_objects_own_layer() {
    let (dir, _) = fixture();
    let upper = |x: i64| format!("upper_{x}");
    let objects: Vec<_> = (0..8)
        .map(|x| json!({"uid": upper(x), "at": [x, 2], "proto": "marker", "layer": "item"}))
        .collect();
    let chunk = json!({"format": "tilewright.chunk/1", "plane": "main", "layer": 1,
        "chunk": [0, 0], "objects": objects});
    fs::create_dir_all(dir.path().join("planes/main/layers/1")).unwrap();
    let path = dir.path().join("planes/main/layers/1/0_0.jsonc");
    fs::write(path, chunk.to_string()).unwrap();
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        catalog["view"]["layer"] = json!(1);
    });
    let mut session = session(dir.path());
    let mut differ = 0;
    for x in 0..8 {
        let action = Action::Select {
            generation: session.generation(),
            key: SelectionKey::Object { uid: upper(x) },
        };
        if session.dispatch(action, &mut Records::default()).is_err() {
            continue; // Outside the view.
        }
        let world = session.world();
        let object = world.object(&upper(x)).unwrap();
        let on = |layer| &world.object_variant(object, layer, [x, 2]).unwrap().id;
        assert_eq!(inspected(&session).look.unwrap().variant, on(1));
        differ += usize::from(on(0) != on(1));
    }
    assert!(differ > 0, "no tile tells the layers apart");
}

/// A copy says of each object what the original says, also turned: a mix
/// picks again where it lands, and a variant for good stays.
#[test]
fn a_copy_keeps_the_looks_of_its_objects() {
    let (dir, _) = fixture();
    edit_json(dir.path(), "planes/main/layers/0/0_0.jsonc", |chunk| {
        let list = chunk["objects"].as_array_mut().unwrap();
        for (x, member) in [(4, json!({"mix": "ruin"})), (5, json!({"variant": "new"}))] {
            let mut object = json!({"uid": format!("m{x}"), "at": [x, 2], "proto": "marker",
                    "layer": "item"});
            object
                .as_object_mut()
                .unwrap()
                .extend(member.as_object().unwrap().clone());
            list.push(object);
        }
    });
    let mut session = session(dir.path());
    let catalog = session.catalog().clone();
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Place);
    assert!(tools.toggle_capture().unwrap());
    // marker_1 on (3, 2) names no look.
    tools.begin_capture([3, 2]).unwrap();
    tools.extend_capture([5, 2]);
    tools
        .finish_capture(session.world(), &catalog)
        .unwrap()
        .unwrap();
    let copied = [None, mix("ruin"), always("new")];
    let held = |tools: &ToolState| -> Vec<_> {
        let objects = tools.stamp_objects(&catalog).unwrap();
        objects.into_iter().map(|object| object.look).collect()
    };
    assert_eq!(held(&tools), copied);
    tools.turn_stamp().unwrap();
    assert_eq!(held(&tools), copied);
    // Publication is checked on Linux only; other platforms refuse it.
    if !cfg!(target_os = "linux") {
        return;
    }
    let revision = session.history().document().revision();
    let action = tools
        .place_action(&catalog, &cell(6, 2), revision, false)
        .unwrap();
    session.dispatch(action, &mut Records::default()).unwrap();
    // Turned, the row stands as a column.
    assert_eq!(looks_at(&session, &[[6, 2], [6, 3], [6, 4]]), copied);
}

#[test]
fn a_catalog_stamp_places_the_looks_it_names() {
    let (dir, _) = fixture();
    edit_json(dir.path(), "preview.jsonc", |catalog| {
        catalog["editing"]["stamps"] = json!([{"name": "row", "objects": [
            {"proto": "marker", "offset": [0, 0]},
            {"proto": "marker", "offset": [1, 0], "mix": "ruin"},
            {"proto": "marker", "offset": [2, 0], "variant": "old"}]}]);
    });
    let mut session = session(dir.path());
    let catalog = session.catalog().clone();
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Place);
    tools.choose_stamp(&catalog, "row").unwrap();
    let revision = session.history().document().revision();
    let action = tools
        .place_action(&catalog, &cell(4, 4), revision, false)
        .unwrap();
    // A look one object's prototype does not have refuses the whole stamp.
    for (look, words) in [
        (
            mix("burnt"),
            "stamp object 2: look refused: the prototype has no mix burnt",
        ),
        (
            always("burnt"),
            "stamp object 2: look refused: the prototype has no variant burnt",
        ),
    ] {
        let mut refused = action.clone();
        let Action::PlaceObjects { objects, .. } = &mut refused else {
            panic!("not a stamp");
        };
        objects[1].look = look;
        let error = session
            .dispatch(refused, &mut Records::default())
            .unwrap_err();
        assert_eq!(error.code(), RefusalCode::InputInvalid);
        assert!(error.to_string().contains(words), "{error}");
        assert!(session.history().pending().is_none());
    }
    // Publication is checked on Linux only; other platforms refuse it.
    if !cfg!(target_os = "linux") {
        return;
    }
    session.dispatch(action, &mut Records::default()).unwrap();
    assert_eq!(
        looks_at(&session, &[[4, 4], [5, 4], [6, 4]]),
        [None, mix("ruin"), always("old")]
    );
}
