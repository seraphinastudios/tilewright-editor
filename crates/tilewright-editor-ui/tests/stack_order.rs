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
    let named = uid.unwrap_or(proto);
    let uid = uid.map_or_else(String::new, |uid| format!("\"uid\": \"{uid}\", "));
    format!(
        "    {{ {uid}\"at\": [{}, {}], \"proto\": \"{proto}\"{rest} }}, /* {named}'s */\n",
        at[0], at[1]
    )
}

/// The neutral sample with a pile on tile (2, 3) between other tiles'
/// objects. In list order: `low` and `far` (item 0), `edge` (edge 9), `flat`
/// (edge 0), `highest` (item 6), a bush without a uid (item 0), `high` (item
/// 4), `top` (item 0), and `zero` (item, its sub-layer spelled `-0`); so the
/// item 0 group is low, far, the bush, top, zero, and `flat` shares their
/// sub-layer but not their render layer.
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
        line(Some("flat"), "lamp", [2, 3], ", \"layer\": \"edge\""),
        line(
            Some("highest"),
            "crate",
            [2, 3],
            ", \"layer\": \"item\", \"sub_layer\": 6",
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
    // Comments above two of them, one of several lines.
    for (name, comment) in [
        ("far", "// far stays here"),
        ("top", "/* top,\n       [2 */"),
    ] {
        let line = format!("    {{ \"uid\": \"{name}\"");
        assert!(objects.contains(&line));
        objects = objects.replace(&line, &format!("    {comment}\n{line}"));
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
    edit_json(&root.join("preview.jsonc"), |catalog| {
        change(catalog["editing"].as_object_mut().unwrap());
    });
}

fn edit_json(path: &Path, change: impl FnOnce(&mut Value)) {
    let text = fs::read_to_string(path).unwrap();
    let syntax = tilewright_jsonc::Document::parse(text, &tilewright_jsonc::Limits::default());
    let syntax = syntax.unwrap();
    let mut value = serde_json::from_str(&syntax.canonical(syntax.root())).unwrap();
    change(&mut value);
    fs::write(path, value.to_string()).unwrap();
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

const START: [&str; 9] = [
    "low", "far", "edge", "flat", "highest", "bush", "high", "top", "zero",
];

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
            [
                "low", "edge", "flat", "highest", "bush", "far", "high", "top", "zero",
            ],
        ),
        (
            "far",
            Down,
            [
                "far", "low", "edge", "flat", "highest", "bush", "high", "top", "zero",
            ],
        ),
        (
            "far",
            Top,
            [
                "low", "edge", "flat", "highest", "bush", "high", "top", "zero", "far",
            ],
        ),
        (
            "top",
            Bottom,
            [
                "top", "low", "far", "edge", "flat", "highest", "bush", "high", "zero",
            ],
        ),
        (
            "top",
            Down,
            [
                "low", "far", "edge", "flat", "highest", "top", "bush", "high", "zero",
            ],
        ),
        (
            "top",
            Up,
            [
                "low", "far", "edge", "flat", "highest", "bush", "high", "zero", "top",
            ],
        ),
        (
            "zero",
            Down,
            [
                "low", "far", "edge", "flat", "highest", "bush", "high", "zero", "top",
            ],
        ),
        (
            "low",
            Up,
            [
                "far", "low", "edge", "flat", "highest", "bush", "high", "top", "zero",
            ],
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
        // Every object with its own comments, above it and behind it, to
        // the byte, in another order.
        let sorted = |text: &str| {
            let list = text
                .split_once("[\n")
                .unwrap()
                .1
                .split_once("  ]")
                .unwrap()
                .0;
            let mut own: Vec<String> = list
                .replace("}, /*", "} /*")
                .split_inclusive("'s */\n")
                .map(str::to_owned)
                .collect();
            own.sort();
            own
        };
        assert_eq!(sorted(&after).len(), 14);
        assert_eq!(sorted(&after), sorted(&before), "{name} {to:?}\n{after}");
        session.dispatch(Action::Undo, &mut records).unwrap();
        assert_eq!(read(), before, "{name} {to:?}");
        session.dispatch(Action::Redo, &mut records).unwrap();
        assert_eq!(read(), after, "{name} {to:?}");
    }
}

/// A session on the fixture whose chunk lists `objects`, brackets and all.
fn listing(objects: &str) -> (tempfile::TempDir, Session) {
    fixture(|root| {
        let head = "\"format\": \"tilewright.chunk/1\", \"plane\": \"main\", \"layer\": 0";
        let text = format!("{{{head}, \"chunk\": [0, 0], \"objects\": {objects}}}\n");
        fs::write(root.join(CHUNK), text).unwrap();
    })
}

/// A crate of the item layer named `name`.
fn plain(name: &str, at: [i64; 2]) -> String {
    let [x, y] = at;
    format!(r#"{{"uid":"{name}","at":[{x},{y}],"proto":"crate","layer":"item"}}"#)
}

/// The list as the chunk file holds it, each object as its name.
fn list_text(dir: &Path) -> String {
    let text = fs::read_to_string(dir.join(CHUNK)).unwrap();
    let mut list = text.split_once("\"objects\": ").unwrap().1.to_owned();
    list.truncate(list.rfind('}').unwrap());
    while let Some(start) = list.find('{') {
        let end = start + list[start..].find('}').unwrap();
        let name = list[start..end].split('"').nth(3).unwrap().to_owned();
        list.replace_range(start..=end, &name);
    }
    list
}

#[test]
fn comments_go_with_the_object_they_stand_at() {
    use StackMove::{Bottom, Down, Top, Up};
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    for (list, name, to, expected) in [
        // Lines above an object, and back again.
        (
            "[\n  // The well.\n  a,\n  // Do not move,\n  // [quest 12].\n  b,\n  // Third.\n  c\n]",
            "b",
            Up,
            "[\n  // The well.\n  a,\n  // Third.\n  c,\n  // Do not move,\n  // [quest 12].\n  b\n]",
        ),
        (
            "[\n  // The well.\n  a,\n  // Third.\n  c,\n  // Do not move,\n  // [quest 12].\n  b\n]",
            "b",
            Down,
            "[\n  // The well.\n  a,\n  // Do not move,\n  // [quest 12].\n  b,\n  // Third.\n  c\n]",
        ),
        // Behind the commas; `z` stands on another tile.
        (
            "[\n  a, // a's\n  z, // z's\n  b, // b's\n  c // c's\n  // The end.\n]",
            "b",
            Up,
            "[\n  a, // a's\n  z, // z's\n  c, // c's\n  b // b's\n  // The end.\n]",
        ),
        (
            "[\n  a, // a's\n  z, // z's\n  b, // b's\n  c // c's\n]",
            "a",
            Top,
            "[\n  z, // z's\n  b, // b's\n  c, // c's\n  a // a's\n]",
        ),
        // Block comments before the comma, and with a comma inside.
        (
            "[ // the pile\r\n  /* a,\r\n   ] */\r\n  a /* , */,\r\n  b\r\n]",
            "b",
            Bottom,
            "[ // the pile\r\n  b,\r\n  /* a,\r\n   ] */\r\n  a /* , */\r\n]",
        ),
        // On one line, where a line comment needs a line end.
        ("[a, z, b]", "a", Up, "[ z, b,a]"),
        ("[a /*1*/, b /*2*/]", "b", Down, "[ b, /*2*/a /*1*/]"),
        ("[a, b // b's\r\n]", "b", Down, "[ b, // b's\r\na\r\n]"),
        ("[a // a's\n, b]", "a", Up, "[ b,a // a's\n]"),
        // A lone carriage return ends no line comment.
        (
            "[\n a, // a's\n b,\r c\n]",
            "b",
            Up,
            "[\n a, // a's\n\r c,\n b\n]",
        ),
    ] {
        let mut objects = list.to_owned();
        for (at, one) in list.char_indices().rev() {
            // A name stands alone, outside the comments.
            let alone = |near: Option<char>| near.is_none_or(|near| " ,[]\r\n".contains(near));
            let line = &list[..at];
            let commented = line.rfind("/*") > line.rfind("*/")
                || line[line.rfind('\n').unwrap_or(0)..].contains("//");
            if "abcz".contains(one)
                && !commented
                && alone(line.chars().next_back())
                && alone(list[at + 1..].chars().next())
            {
                let tile = if one == 'z' { [5, 1] } else { [2, 3] };
                objects.replace_range(at..=at, &plain(&one.to_string(), tile));
            }
        }
        let (dir, mut session) = listing(&objects);
        assert_eq!(list_text(dir.path()), list);
        let before = fs::read(dir.path().join(CHUNK)).unwrap();
        let mut records = Records::default();
        let action = reorder(&session, name, to);
        session.dispatch(action, &mut records).unwrap();
        assert_eq!(list_text(dir.path()), expected, "{list} {name} {to:?}");
        session.dispatch(Action::Undo, &mut records).unwrap();
        assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), before);
    }
}

#[test]
fn comments_too_long_for_a_transaction_refuse_the_move() {
    let long = "  // A line of a very long comment.\n".repeat(30_000);
    let (a, b) = (plain("a", [2, 3]), plain("b", [2, 3]));
    let (dir, mut session) = listing(&format!("[\n{long}  {a},\n  {b}\n]"));
    let before = fs::read(dir.path().join(CHUNK)).unwrap();
    let action = reorder(&session, "b", StackMove::Down);
    let error = session
        .dispatch(action, &mut Records::default())
        .unwrap_err();
    assert_eq!(error.code(), RefusalCode::InputBudget, "{error}");
    assert_eq!(fs::read(dir.path().join(CHUNK)).unwrap(), before);
}

/// One object of the model: the lines above it, its text before the comma
/// and the rest of its line.
#[derive(Clone)]
struct Entry {
    name: String,
    x: i64,
    above: String,
    inner: String,
    behind: String,
}

/// The list as the model writes it, one object a line.
fn written(list: &[Entry], line_end: &str) -> String {
    let mut text = format!("[ // kept{line_end}");
    for (index, one) in list.iter().enumerate() {
        let object = plain(&one.name, [one.x, 3]);
        let comma = if index + 1 < list.len() { "," } else { "" };
        for part in [&one.above, "  ", &object, &one.inner, comma, &one.behind] {
            text += part;
        }
        text += line_end;
    }
    text + "  // kept too" + line_end + "]"
}

#[test]
fn random_moves_write_what_a_plain_model_of_the_list_says() {
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    let mut seed = 7_u64;
    let mut pick = |count: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed % 1000).unwrap() % count
    };
    let mut edits = 0;
    for round in 0..40 {
        let line_end = if round % 3 == 0 { "\r\n" } else { "\n" };
        let mut list = Vec::new();
        for index in 0..2 + pick(6) {
            let aboves = [
                String::new(),
                format!("  // above {index}, ]{line_end}"),
                format!("{line_end}  /* above {index},{line_end} // */{line_end}"),
            ];
            list.push(Entry {
                name: format!("o{index}"),
                x: if pick(3) == 0 { 3 } else { 2 },
                above: aboves[pick(3)].clone(),
                inner: ["", " /* , inner // */"][pick(2)].into(),
                behind: ["", " // behind, /*", " /* behind */ "][pick(3)].into(),
            });
        }
        let (dir, mut session) = listing(&written(&list, line_end));
        let read = || fs::read_to_string(dir.path().join(CHUNK)).unwrap();
        let start = read();
        let mut records = Records::default();
        let mut done = 0;
        for _ in 0..8 {
            // The last object has no comma for a comment to stand before.
            let bottom = list.last_mut().unwrap();
            bottom.behind = std::mem::take(&mut bottom.inner) + &bottom.behind;
            let own = pick(list.len());
            let to = StackMove::ALL[pick(4)];
            // Every object is of one layer and sub-layer: its tile is its
            // group.
            let tile: Vec<usize> = (0..list.len())
                .filter(|other| list[*other].x == list[own].x)
                .collect();
            let place = tile.iter().position(|other| *other == own).unwrap();
            let end = tile.len() - 1;
            let target = match to {
                StackMove::Up => end.min(place + 1),
                StackMove::Down => place.saturating_sub(1),
                StackMove::Top => end,
                StackMove::Bottom => 0,
            };
            let action = reorder(&session, &list[own].name, to);
            let result = session.dispatch(action, &mut records);
            if target == place {
                assert_eq!(result.unwrap_err().code(), RefusalCode::ChangeNone);
                continue;
            }
            result.unwrap();
            // Right before the tile's object it goes behind, or right after
            // the tile's last one.
            let entry = list.remove(own);
            let others: Vec<usize> = (0..list.len())
                .filter(|other| list[*other].x == entry.x)
                .collect();
            let at = others
                .get(target)
                .map_or_else(|| others[end - 1] + 1, |at| *at);
            list.insert(at, entry);
            assert!(
                read().contains(&written(&list, line_end)),
                "{to:?}\n{}",
                read()
            );
            done += 1;
        }
        for _ in 0..done {
            session.dispatch(Action::Undo, &mut records).unwrap();
        }
        assert_eq!(read(), start);
        edits += done;
    }
    assert!(edits > 100, "{edits}");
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
    assert_eq!(edge.edge(StackMove::Bottom), "Below it: sub-layer 0");
    let high = place("high");
    assert_eq!(
        (high.above, high.below),
        (Beyond::SubLayer(6), Beyond::SubLayer(0))
    );
    // Of the group's sub-layer but another render layer: a group of its own.
    let flat = place("flat");
    assert_eq!((flat.in_front, flat.count), (0, 1));
    assert_eq!(
        flat.edge(StackMove::Bottom),
        "Below it: no object on this tile"
    );
    // Whether a move does something is whether it has a destination.
    for name in [
        "low", "far", "edge", "flat", "highest", "high", "top", "zero", "chest",
    ] {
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
fn what_lies_beyond_follows_the_picture_where_ground_layers_come_first() {
    // The profile lists `sys` before the ground layers, which are drawn
    // under every other layer all the same.
    let (_dir, session) = fixture(|root| {
        edit_json(&root.join("profile/profile.jsonc"), |profile| {
            profile["render_layers"] = json!(["sys", "floor", "edge", "item"]);
            assert_eq!(profile["ground_layers"], json!(["floor", "edge"]));
        });
        edit_json(&root.join(CHUNK), |chunk| {
            chunk["objects"] = json!([
                {"uid": "sys", "at": [2, 3], "proto": "crate", "layer": "sys"},
                {"uid": "plate", "at": [2, 3], "proto": "stone", "layer": "floor"},
                {"uid": "front", "at": [2, 3], "proto": "bush", "layer": "item"},
            ]);
        });
    });
    let beyond = |name: &str| {
        let place = stack_order::place(session.history().document().world(), name).unwrap();
        (place.below, place.above)
    };
    let layer = |name| Beyond::Layer(Some(name));
    assert_eq!(beyond("plate"), (Beyond::Nothing, layer("sys")));
    assert_eq!(beyond("sys"), (layer("floor"), layer("item")));
    assert_eq!(beyond("front"), (layer("sys"), Beyond::Nothing));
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
        ("flat", StackMove::Up, "Above it: sub-layer 9"),
        ("high", StackMove::Up, "Above it: sub-layer 6"),
        ("highest", StackMove::Up, "Above it: no object on this tile"),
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
fn a_sub_layer_edit_expects_what_the_source_holds() {
    // Publication is checked, which only Linux provides (see `session.rs`).
    if !cfg!(target_os = "linux") {
        return;
    }
    let (_dir, mut session) = fixture(|_| {});
    let member = |name: &str, op: Value| {
        let mut whole = json!({"object": {"uid": name}, "pointer": ["sub_layer"]});
        let members = whole.as_object_mut().unwrap();
        members.extend(op.as_object().unwrap().clone());
        whole
    };
    for (name, expected) in [
        (
            "low",
            vec![
                json!({"op": "test", "absent": true}),
                json!({"op": "set", "value": 3}),
            ],
        ),
        ("high", vec![json!({"op": "set", "expect": 4, "value": 3})]),
    ] {
        let expected: Vec<Value> = expected.into_iter().map(|op| member(name, op)).collect();
        let action = sub_layer(&session, name, 3);
        let mut sealed = Value::Null;
        session
            .dispatch_checked(action, &mut Records::default(), |prepared| {
                sealed = serde_json::from_str(prepared.change.sealed()).unwrap();
                Ok(())
            })
            .unwrap();
        assert_eq!(sealed["operations"], json!(expected));
        session
            .dispatch(Action::Undo, &mut Records::default())
            .unwrap();
    }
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
