// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Draw-order editing (ADR 0024): an object's place within its render layer
//! and sub-layer on its tile, and its sub-layer. Each is one published edit
//! whose undo gives the exact bytes back.
use serde_json::{Value, json};
use std::{fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewLimits, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::stack_order::{self, Beyond, StackMove};
use tilewright_editor_ui::{Action, RefusalCode, Session};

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

/// One object line of the pile, with its own spelling and comment.
fn line(uid: Option<&str>, proto: &str, at: [i64; 2], rest: &str) -> String {
    let uid = uid.map_or_else(String::new, |uid| format!("\"uid\": \"{uid}\", "));
    format!(
        "    {{ {uid}\"at\": [{}, {}], \"proto\": \"{proto}\"{rest} }}, /* {proto} */\n",
        at[0], at[1]
    )
}

/// The neutral sample with a pile on tile (2, 3) between other tiles'
/// objects. In list order: `low` and `far` (item 0), `edge` (edge layer), a
/// bush without a uid (item 0), `high` (item 4), `top` (item 0), and `zero`
/// (item, its sub-layer spelled `-0`); so the item 0 group is low, far, the
/// bush, top, zero.
fn pile(root: &Path) {
    let item = ", \"layer\": \"item\"";
    let mut objects = String::new();
    for one in [
        line(Some("other_a"), "crate", [2, 2], item),
        line(Some("low"), "crate", [2, 3], item),
        line(Some("other_b"), "crate", [3, 3], item),
        line(
            Some("far"),
            "stone",
            [2, 3],
            ", \"layer\": \"item\", \"sub_layer\": 0",
        ),
        line(
            Some("edge"),
            "lamp",
            [2, 3],
            ", \"layer\": \"edge\", \"sub_layer\": 9",
        ),
        line(None, "bush", [2, 3], item),
        line(
            Some("high"),
            "crate",
            [2, 3],
            ", \"layer\": \"item\", \"sub_layer\": 4",
        ),
        line(Some("top"), "marker", [2, 3], item),
        line(Some("other_c"), "crate", [2, 2], item),
        line(
            Some("zero"),
            "crate",
            [2, 3],
            ", \"layer\": \"item\", \"sub_layer\": -0",
        ),
        line(Some("outside"), "crate", [20, 3], item),
        line(
            Some("chest"),
            "crate",
            [4, 4],
            ", \"layer\": \"item\", \"inventory\": [{ \"uid\": \"held\", \"proto\": \"stone\" }]",
        ),
    ] {
        objects.push_str(&one);
    }
    // No comma after the last one.
    let last = objects.rfind("}, /*").unwrap();
    objects.replace_range(last..=last + 1, "}");
    fs::write(
        root.join(CHUNK),
        format!(
            "{{\n  \"format\": \"tilewright.chunk/1\",\n  \"plane\": \"main\",\n  \"layer\": 0,\n  \"chunk\": [0, 0],\n  \"objects\": [\n{objects}  ]\n}}\n"
        ),
    )
    .unwrap();
    // The markers the catalog grants by uid are gone with the old chunk.
    edit_catalog(root, |editing| {
        editing.insert("movable_uids".into(), json!([]));
        editing.insert("fields".into(), json!([]));
    });
}

fn edit_catalog(root: &Path, change: impl FnOnce(&mut serde_json::Map<String, Value>)) {
    let path = root.join("preview.jsonc");
    let mut catalog: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(catalog["editing"].as_object_mut().unwrap());
    fs::write(path, catalog.to_string()).unwrap();
}

fn fixture(configure: impl FnOnce(&Path)) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    // The gates lead to anchors and tiles; the pile replaces the chunk.
    pile(dir.path());
    configure(dir.path());
    let document = WorldDocument::open(dir.path()).unwrap();
    let (catalog, resources) = loader::load(
        document.source(),
        document.world(),
        PreviewLimits::default(),
    )
    .unwrap();
    (
        dir,
        Session::new(
            History::new(document),
            catalog,
            resources,
            tilewright_editor_ui::Actor::new("editor:prototype").unwrap(),
        ),
    )
}

#[derive(Default)]
struct Records(Vec<String>);
impl RecoveryStore for Records {
    fn retain(&mut self, inverse: &str) -> Result<(), String> {
        self.0.push(inverse.into());
        Ok(())
    }
}

fn reorder(session: &Session, uid: &str, to: StackMove) -> Action {
    Action::Reorder {
        uid: uid.into(),
        to,
        expected: session.history().document().revision(),
    }
}
fn sub_layer(session: &Session, uid: &str, sub_layer: i16) -> Action {
    Action::SetSubLayer {
        uid: uid.into(),
        sub_layer,
        expected: session.history().document().revision(),
    }
}

/// The objects of a tile of the chunk in list order, by uid or prototype.
fn tile(session: &Session, at: [u16; 2]) -> Vec<String> {
    let world = session.history().document().world();
    world.planes()["main"]
        .chunks
        .values()
        .flat_map(|chunk| &chunk.objects)
        .filter(|object| object.at == Some(at))
        .map(|object| object.uid.clone().unwrap_or_else(|| object.proto.clone()))
        .collect()
}

const START: [&str; 7] = ["low", "far", "edge", "bush", "high", "top", "zero"];

#[test]
fn each_move_is_one_edit_and_its_undo_gives_the_bytes_back() {
    use StackMove::{Bottom, Down, Top, Up};
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    for (name, to, expected) in [
        (
            "far",
            Up,
            ["low", "edge", "bush", "far", "high", "top", "zero"],
        ),
        (
            "far",
            Down,
            ["far", "low", "edge", "bush", "high", "top", "zero"],
        ),
        (
            "far",
            Top,
            ["low", "edge", "bush", "high", "top", "zero", "far"],
        ),
        (
            "top",
            Bottom,
            ["top", "low", "far", "edge", "bush", "high", "zero"],
        ),
        (
            "top",
            Down,
            ["low", "far", "edge", "top", "bush", "high", "zero"],
        ),
        (
            "top",
            Up,
            ["low", "far", "edge", "bush", "high", "zero", "top"],
        ),
        (
            "zero",
            Down,
            ["low", "far", "edge", "bush", "high", "zero", "top"],
        ),
        (
            "low",
            Up,
            ["far", "low", "edge", "bush", "high", "top", "zero"],
        ),
    ] {
        let (dir, mut session) = fixture(|_| {});
        let read = || fs::read_to_string(dir.path().join(CHUNK)).unwrap();
        let before = read();
        assert_eq!(tile(&session, [2, 3]), START);
        let mut records = Records::default();
        let action = reorder(&session, name, to);
        session.dispatch(action, &mut records).unwrap();
        assert_eq!(tile(&session, [2, 3]), expected, "{name} {to:?}");
        // One record, one step; every other tile as it was.
        assert_eq!(records.0.len(), 1);
        assert_eq!(session.history().depths(), (1, 0));
        assert_eq!(tile(&session, [2, 2]), ["other_a", "other_c"]);
        assert_eq!(tile(&session, [3, 3]), ["other_b"]);
        let after = read();
        assert_ne!(after, before);
        // The same objects, layers and sub-layers, in another order. World
        // leaves a comment behind an object's comma where it stands.
        let sorted = |text: &str| {
            let mut lines: Vec<String> = text
                .lines()
                .map(|line| line.split("/*").next().unwrap())
                .map(|line| line.replace(',', "").trim().to_owned())
                .collect();
            lines.sort();
            lines
        };
        assert_eq!(sorted(&after), sorted(&before), "{name} {to:?}\n{after}");
        session.dispatch(Action::Undo, &mut records).unwrap();
        assert_eq!(read(), before, "{name} {to:?}");
        session.dispatch(Action::Redo, &mut records).unwrap();
        assert_eq!(read(), after, "{name} {to:?}");
    }
}

#[test]
fn a_place_says_its_group_and_what_lies_beyond() {
    let (_dir, session) = fixture(|_| {});
    let world = session.history().document().world();
    let place = |name: &str| stack_order::place(world, name).unwrap();
    let far = place("far");
    assert_eq!((far.layer, far.sub_layer), (Some("item"), 0));
    assert_eq!((far.in_front, far.count), (3, 5));
    assert_eq!(far.above, Beyond::SubLayer(4));
    assert_eq!(far.below, Beyond::Layer(Some("edge")));
    assert_eq!(far.edge(StackMove::Top), "Above it: sub-layer 4");
    assert_eq!(far.edge(StackMove::Down), "Below it: edge layer");
    let edge = place("edge");
    assert_eq!((edge.in_front, edge.count), (0, 1));
    assert_eq!(edge.edge(StackMove::Up), "Above it: item layer");
    assert_eq!(
        edge.edge(StackMove::Bottom),
        "Below it: no object on this tile"
    );
    assert_eq!(place("high").below, Beyond::SubLayer(0));
    // Whether a move does something is whether it has a destination.
    for name in ["low", "far", "edge", "high", "top", "zero", "chest"] {
        for to in StackMove::ALL {
            assert_eq!(
                place(name).can(to),
                stack_order::destination(world, name, to).is_some(),
                "{name} {to:?}"
            );
        }
    }
    for name in ["held", "nobody"] {
        assert_eq!(stack_order::place(world, name), None);
        assert_eq!(stack_order::destination(world, name, StackMove::Up), None);
    }
}

#[test]
fn an_object_at_the_edge_of_its_group_stays_and_the_refusal_says_why() {
    let (dir, mut session) = fixture(|_| {});
    let before = fs::read(dir.path().join(CHUNK)).unwrap();
    let mut records = Records::default();
    for (name, to, words) in [
        (
            "zero",
            StackMove::Up,
            "at the top of its render layer and sub-layer on this tile. Above it: sub-layer 4",
        ),
        ("zero", StackMove::Top, "Above it: sub-layer 4"),
        (
            "low",
            StackMove::Down,
            "at the bottom of its render layer and sub-layer on this tile. Below it: edge layer",
        ),
        ("low", StackMove::Bottom, "Below it: edge layer"),
        ("edge", StackMove::Up, "Above it: item layer"),
        ("high", StackMove::Down, "Below it: sub-layer 0"),
        ("high", StackMove::Up, "Above it: no object on this tile"),
        (
            "chest",
            StackMove::Bottom,
            "Below it: no object on this tile",
        ),
    ] {
        let action = reorder(&session, name, to);
        let error = session.dispatch(action, &mut records).unwrap_err();
        assert_eq!(error.code(), RefusalCode::ChangeNone, "{name} {to:?}");
        assert!(error.message().ends_with(words), "{name} {to:?}: {error}");
    }
    assert!(records.0.is_empty());
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), before);
}

#[test]
fn a_sub_layer_is_one_edit_within_the_formats_range() {
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    let (dir, mut session) = fixture(|_| {});
    let read = || fs::read_to_string(dir.path().join(CHUNK)).unwrap();
    let before = read();
    let mut records = Records::default();
    // Absent, spelled 0, spelled -0, and another value.
    for (name, value) in [
        ("low", i16::MAX),
        ("far", i16::MIN),
        ("zero", 5),
        ("high", 0),
        ("high", -1),
    ] {
        let action = sub_layer(&session, name, value);
        session.dispatch(action, &mut records).unwrap();
        let world = session.history().document().world();
        assert_eq!(world.object(name).unwrap().sub_layer, value);
        // Its place in the list stays.
        assert_eq!(tile(&session, [2, 3]), START);
        assert_ne!(read(), before);
        session.dispatch(Action::Undo, &mut records).unwrap();
        assert_eq!(read(), before, "{name} {value}");
    }
    // The value it has, however the source spells it, is no change.
    let count = records.0.len();
    for (name, value) in [("low", 0), ("far", 0), ("zero", 0), ("high", 4)] {
        let action = sub_layer(&session, name, value);
        let error = session.dispatch(action, &mut records).unwrap_err();
        assert_eq!(error.code(), RefusalCode::ChangeNone, "{name}");
    }
    assert_eq!(records.0.len(), count);
    // An object lifted over its group joins the other one, by list order.
    let action = sub_layer(&session, "low", 4);
    session.dispatch(action, &mut records).unwrap();
    let world = session.history().document().world();
    let place = stack_order::place(world, "low").unwrap();
    assert_eq!((place.in_front, place.count), (1, 2));
}

#[test]
fn a_refused_edit_says_why_and_writes_nothing() {
    let mut records = Records::default();
    let mut refused = |session: &mut Session, name: &str, code: RefusalCode| {
        for action in [
            reorder(session, name, StackMove::Up),
            sub_layer(session, name, 7),
        ] {
            let error = session.dispatch(action, &mut records).unwrap_err();
            assert_eq!(error.code(), code, "{name}: {error}");
        }
        assert!(records.0.is_empty());
    };
    let (dir, mut session) = fixture(|_| {});
    let before = fs::read(dir.path().join(CHUNK)).unwrap();
    refused(&mut session, "nobody", RefusalCode::TargetUnknown);
    refused(&mut session, "held", RefusalCode::TargetUnsupported);
    refused(&mut session, "outside", RefusalCode::ScopeOutsideView);
    // Made for another revision.
    for action in [
        Action::Reorder {
            uid: "far".into(),
            to: StackMove::Up,
            expected: [7; 32],
        },
        Action::SetSubLayer {
            uid: "far".into(),
            sub_layer: 7,
            expected: [7; 32],
        },
    ] {
        let error = session
            .dispatch(action, &mut Records::default())
            .unwrap_err();
        assert_eq!(error.code(), RefusalCode::RevisionStale, "{error}");
    }
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), before);
    // The object grant is what allows it, not the per-uid movement one.
    let (_dir, mut session) = fixture(|root| {
        edit_catalog(root, |editing| {
            editing.remove("objects");
            editing.insert("movable_uids".into(), json!(["far"]));
        });
    });
    refused(&mut session, "far", RefusalCode::GrantMissing);
}
