// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Read-only warnings for the object deletions of a prepared change. They inform the
//! author and never refuse or block the transaction.
use std::collections::{BTreeMap, BTreeSet, HashSet};

use tilewright_source::{Object, Portal, World};

/// At most this many deletions in one transaction are described.
const MAXIMUM_DESCRIBED: usize = 8;
/// At most this many dependent names are listed per warning.
const MAXIMUM_NAMES: usize = 3;
/// Displayed identifiers are cut to this many characters.
const MAXIMUM_NAME_CHARS: usize = 64;

/// Warnings for each `object.remove` in `sealed`, judged against the
/// `committed` World that still holds the object. A removal addressed by
/// uid is described by its uid; one addressed by tile and stack index by
/// the object at that index in the committed World, after the removals
/// before it on the same tile, as World carries them out in order. A
/// tile+index removal after an `object.insert` or `object.move` in the
/// same transaction is not described, since its index no longer names a
/// committed object. A portal the transaction removes too (one of the
/// objects or in one's inventory) is not listed as targeting a tile. At
/// most [`MAXIMUM_DESCRIBED`] objects with something to say are described;
/// objects with nothing to say (no uid, no inventory, nothing targeting
/// their tile) neither count nor add the closing line.
pub(crate) fn warnings(committed: &World, sealed: &str) -> Vec<String> {
    let limits = tilewright_jsonc::Limits::default();
    let Ok(document) = tilewright_jsonc::Document::parse(sealed.to_owned(), &limits) else {
        return Vec::new();
    };
    let Some(operations) = document
        .root()
        .get("operations")
        .and_then(tilewright_jsonc::Value::as_array)
    else {
        return Vec::new();
    };
    // Per tile, the committed stack indices still present.
    let mut stacks: BTreeMap<(String, i32, [i64; 2]), Vec<usize>> = BTreeMap::new();
    let mut disturbed = false;
    let mut targets = Vec::new();
    for operation in operations {
        let op = operation
            .get("op")
            .and_then(tilewright_jsonc::Value::as_str);
        if matches!(op, Some("object.insert" | "object.move")) {
            disturbed = true;
        }
        if op != Some("object.remove") {
            continue;
        }
        let target = if let Some(uid) = operation
            .get("uid")
            .and_then(tilewright_jsonc::Value::as_str)
        {
            world_object(committed, uid)
        } else if disturbed {
            None
        } else {
            tile_object(committed, operation, &mut stacks)
        };
        if let Some(target) = target {
            targets.push(target);
        }
    }
    // Every object the transaction removes, inventories included.
    let mut removed: HashSet<*const Object> = HashSet::new();
    for (object, _, _) in &targets {
        let mut pending = vec![*object];
        while let Some(entry) = pending.pop() {
            removed.insert(std::ptr::from_ref(entry));
            pending.extend(entry.inventory.iter());
        }
    }
    // What targets each removed object's tile, found in one pass.
    let tiles: BTreeSet<Place> = targets
        .iter()
        .filter_map(|(_, _, place)| place.clone())
        .collect();
    let dependents = dependents(committed, &removed, &tiles);
    let mut lines = Vec::new();
    let mut described = 0usize;
    for (object, name, place) in targets {
        let mut said = Vec::new();
        describe(object, name, place.as_ref(), &dependents, &mut said);
        if said.is_empty() {
            continue;
        }
        if described == MAXIMUM_DESCRIBED {
            lines.push("Further deletions are not described here.".into());
            break;
        }
        described += 1;
        lines.extend(said);
    }
    lines
}

/// Where a placed object is: its plane, spatial layer and plane tile.
type Place = (String, i32, [i64; 2]);

/// The object with `uid`, its name and its place.
fn world_object<'w>(world: &'w World, uid: &str) -> Option<(&'w Object, String, Option<Place>)> {
    Some((world.object(uid)?, short(uid), tile(world, uid)))
}

/// The committed object a tile+index `object.remove` names, after the
/// removals before it on the same tile; its name (its uid, or its
/// prototype and tile); and its place.
fn tile_object<'w>(
    world: &'w World,
    operation: &tilewright_jsonc::Value,
    stacks: &mut BTreeMap<(String, i32, [i64; 2]), Vec<usize>>,
) -> Option<(&'w Object, String, Option<Place>)> {
    let plane = operation
        .get("plane")
        .and_then(tilewright_jsonc::Value::as_str)?;
    let layer = i32::try_from(operation.get("layer")?.as_i64()?).ok()?;
    let at = match operation
        .get("at")
        .and_then(tilewright_jsonc::Value::as_array)?
    {
        [x, y] => [x.as_i64()?, y.as_i64()?],
        _ => return None,
    };
    let index = usize::try_from(operation.get("index")?.as_i64()?).ok()?;
    let source = world.planes().get(plane)?;
    let present = stacks
        .entry((plane.to_owned(), layer, at))
        .or_insert_with(|| {
            let mut count = 0;
            while crate::remove_objects::object_at(source, layer, at, count).is_some() {
                count += 1;
            }
            (0..count).collect()
        });
    if index >= present.len() {
        return None;
    }
    let committed = present.remove(index);
    let object = crate::remove_objects::object_at(source, layer, at, committed)?;
    let name = object.uid.as_deref().map_or_else(
        || format!("the {} at ({}, {})", short(&object.proto), at[0], at[1]),
        short,
    );
    Some((object, name, Some((plane.to_owned(), layer, at))))
}

fn describe(
    object: &Object,
    name: String,
    place: Option<&Place>,
    dependents: &BTreeMap<Place, Vec<String>>,
    lines: &mut Vec<String>,
) {
    let (carried, mut uids) = inventory(object);
    if carried > 0 {
        lines.push(format!(
            "Warning: {name} holds {carried} inventory object{}; deleting it deletes them too.",
            plural(carried)
        ));
    }
    if let Some((place, dependents)) = place.and_then(|place| Some((place, dependents.get(place)?)))
    {
        let at = place.2;
        if !dependents.is_empty() {
            let listed = list(dependents);
            let one = dependents.len() == 1;
            lines.push(format!(
                "Warning: {listed} target{} this object's tile ({}, {}); {} will still target that tile after the deletion.",
                if one { "s" } else { "" },
                at[0],
                at[1],
                if one { "it" } else { "they" },
            ));
        }
    }
    if object.uid.is_some() {
        uids.insert(0, name);
    }
    if uids.is_empty() {
        return;
    }
    let one = uids.len() == 1;
    lines.push(format!(
        "Uid{} {} {} removed with the object; do not reuse {} for other objects.",
        if one { "" } else { "s" },
        list(&uids),
        if one { "is" } else { "are" },
        if one { "it" } else { "them" },
    ));
}

/// The first names, then a count of the rest.
fn list(names: &[String]) -> String {
    let mut listed = names
        .iter()
        .take(MAXIMUM_NAMES)
        .cloned()
        .collect::<Vec<_>>();
    if names.len() > MAXIMUM_NAMES {
        listed.push(format!("{} more", names.len() - MAXIMUM_NAMES));
    }
    listed.join(", ")
}

/// The number of objects nested in the inventory at any depth, and the
/// shortened uids among them in source order.
fn inventory(object: &Object) -> (usize, Vec<String>) {
    let mut count = 0usize;
    let mut uids = Vec::new();
    let mut pending: Vec<&Object> = object.inventory.iter().rev().collect();
    while let Some(entry) = pending.pop() {
        count = count.saturating_add(1);
        if let Some(uid) = &entry.uid {
            uids.push(short(uid));
        }
        pending.extend(entry.inventory.iter().rev());
    }
    (count, uids)
}

/// The plane, spatial layer and plane coordinates of a placed object.
fn tile(world: &World, uid: &str) -> Option<(String, i32, [i64; 2])> {
    let location = world.object_location(uid)?;
    let at = world.object(uid)?.at?;
    let size = i64::from(world.planes().get(&location.plane)?.chunk_size);
    let global = |chunk: i64, local: u16| chunk.checked_mul(size)?.checked_add(i64::from(local));
    Some((
        location.plane.clone(),
        location.chunk.0,
        [
            global(location.chunk.1, at[0])?,
            global(location.chunk.2, at[1])?,
        ],
    ))
}

/// For each tile of `tiles`, the anchors of its plane on it, then the
/// portals anywhere that lead to it, other than the objects the
/// transaction removes (`removed`), as names, in one pass over the World.
fn dependents(
    world: &World,
    removed: &HashSet<*const Object>,
    tiles: &BTreeSet<Place>,
) -> BTreeMap<Place, Vec<String>> {
    let mut names: BTreeMap<Place, Vec<String>> = BTreeMap::new();
    if tiles.is_empty() {
        return names;
    }
    for tile in tiles {
        let (plane, layer, at) = tile;
        let mut found = Vec::new();
        if let Some(home) = world.planes().get(plane) {
            for (id, anchor) in &home.anchors {
                if anchor.layer == *layer && anchor.at == *at {
                    found.push(format!("anchor {}", short(id)));
                }
            }
        }
        names.insert(tile.clone(), found);
    }
    for (source_plane, source) in world.planes() {
        for chunk in source.chunks.values() {
            for object in chunk.depth_first() {
                let Some(portal) = &object.portal else {
                    continue;
                };
                if removed.contains(&std::ptr::from_ref(object)) {
                    continue;
                }
                let target = match portal {
                    Portal::Location {
                        plane: target,
                        layer,
                        at,
                    } => Some((target.as_deref().unwrap_or(source_plane), *layer, *at)),
                    Portal::Anchor {
                        plane: target,
                        anchor,
                    } => {
                        let target = target.as_deref().unwrap_or(source_plane);
                        world
                            .planes()
                            .get(target)
                            .and_then(|p| p.anchors.get(anchor))
                            .map(|a| (target, a.layer, a.at))
                    }
                };
                let Some((plane, layer, at)) = target else {
                    continue;
                };
                if let Some(found) = names.get_mut(&(plane.to_owned(), layer, at)) {
                    found.push(object.uid.as_deref().map_or_else(
                        || "an unnamed portal".to_owned(),
                        |id| format!("portal {}", short(id)),
                    ));
                }
            }
        }
    }
    names
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

pub(crate) fn short(text: &str) -> String {
    if text.chars().count() <= MAXIMUM_NAME_CHARS {
        return text.into();
    }
    let mut cut: String = text.chars().take(MAXIMUM_NAME_CHARS - 1).collect();
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::{MAXIMUM_DESCRIBED, MAXIMUM_NAME_CHARS, warnings};
    use serde_json::{Value, json};
    use std::{fs, path::Path};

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

    fn removals(uids: &[&str]) -> String {
        let operations: Vec<Value> = uids
            .iter()
            .map(|uid| json!({"op": "object.remove", "uid": uid, "expect": {"proto": "marker"}}))
            .collect();
        json!({"format": "tilewright.transaction/1", "title": "t", "actor": "test",
            "operations": operations})
        .to_string()
    }

    /// Times `warnings` for 1,024 tile+index removals of plain markers in a
    /// world of about 100,000 objects (100 more chunks of 1,000, every
    /// hundredth a portal). Prints the time.
    #[test]
    #[ignore = "measurement of the warnings' cost; slow"]
    fn measure_warnings_in_a_large_world() {
        let dir = tempfile::tempdir().unwrap();
        copy_tree(
            &tilewright_editor_testkit::fixture_world("prototype-neutral"),
            dir.path(),
        );
        let path = dir.path().join("planes/main/layers/0/0_0.jsonc");
        let mut template: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        for cx in 1..=100i64 {
            let mut chunk = template.clone();
            chunk["chunk"] = json!([cx, 3]);
            let objects: Vec<Value> = (0..1000i64)
                .map(|index| {
                    let mut object = json!({"at": [index % 32, (index / 32) % 32],
                        "proto": "marker", "layer": "item"});
                    if index % 100 == 0 {
                        object["uid"] = json!(format!("p_{cx}_{index}"));
                        object["portal"] = json!({"layer": 0, "at": [index % 16, 15]});
                    }
                    object
                })
                .collect();
            chunk["objects"] = json!(objects);
            fs::write(
                dir.path()
                    .join(format!("planes/main/layers/0/{cx}_3.jsonc")),
                serde_json::to_vec(&chunk).unwrap(),
            )
            .unwrap();
        }
        let objects = template["objects"].as_array_mut().unwrap();
        for index in 0..1024i64 {
            objects.push(json!({"at": [8 + index % 8, 8 + (index / 8) % 8],
                "proto": "marker", "layer": "item"}));
        }
        fs::write(&path, serde_json::to_vec(&template).unwrap()).unwrap();
        let world = tilewright_source::load(dir.path()).unwrap();
        let operations: Vec<Value> = (8..16i64)
            .flat_map(|x| (8..16i64).map(move |y| [x, y]))
            .flat_map(|at| {
                (0..16usize).rev().map(move |index| {
                    json!({"op": "object.remove", "plane": "main", "layer": 0, "at": at,
                        "index": index, "expect": {"proto": "marker"}})
                })
            })
            .collect();
        assert_eq!(operations.len(), 1024);
        let sealed =
            json!({"format": "tilewright.transaction/1", "operations": operations}).to_string();
        let started = std::time::Instant::now();
        let lines = warnings(&world, &sealed);
        println!("warnings: {} lines, {:?}", lines.len(), started.elapsed());
    }

    /// Removals by tile and index name the committed object World removes
    /// when it carries them out in order: index 0 twice on one tile is the
    /// bottom object, then the one that was above it. After an insertion
    /// or a move in the same transaction they are not described.
    #[test]
    fn tile_and_index_removals_follow_the_order_world_carries_them_out_in() {
        let dir = tempfile::tempdir().unwrap();
        copy_tree(
            &tilewright_editor_testkit::fixture_world("prototype-neutral"),
            dir.path(),
        );
        let path = dir.path().join("planes/main/layers/0/0_0.jsonc");
        let mut chunk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let objects = chunk["objects"].as_array_mut().unwrap();
        objects.push(json!({"uid": "low", "at": [9, 9], "proto": "marker", "layer": "item"}));
        objects.push(json!({"at": [9, 9], "proto": "bush", "layer": "item",
            "inventory": [{"uid": "kept", "proto": "marker"}]}));
        objects.push(json!({"uid": "top", "at": [9, 9], "proto": "marker", "layer": "item"}));
        fs::write(&path, serde_json::to_vec_pretty(&chunk).unwrap()).unwrap();
        let world = tilewright_source::load(dir.path()).unwrap();
        let remove = |index: usize| {
            json!({"op": "object.remove", "plane": "main", "layer": 0, "at": [9, 9],
                "index": index, "expect": {"proto": "marker"}})
        };
        let transaction = |operations: Vec<Value>| {
            json!({"format": "tilewright.transaction/1", "operations": operations}).to_string()
        };
        assert_eq!(
            warnings(&world, &transaction(vec![remove(0), remove(0), remove(0)])),
            [
                "Uid low is removed with the object; do not reuse it for other objects.",
                "Warning: the bush at (9, 9) holds 1 inventory object; deleting it deletes them too.",
                "Uid kept is removed with the object; do not reuse it for other objects.",
                "Uid top is removed with the object; do not reuse it for other objects.",
            ]
        );
        // Past the tile's stack: nothing to describe.
        assert!(warnings(&world, &transaction(vec![remove(3)])).is_empty());
        let insert = json!({"op": "object.insert", "plane": "main", "layer": 0, "at": [9, 9],
            "index": 0, "object": {"proto": "marker"}});
        assert!(warnings(&world, &transaction(vec![insert, remove(0)])).is_empty());
    }

    #[test]
    fn descriptions_names_and_identifiers_are_bounded() {
        let long = format!("long_{}", "x".repeat(70));
        let dir = tempfile::tempdir().unwrap();
        copy_tree(
            &tilewright_editor_testkit::fixture_world("prototype-neutral"),
            dir.path(),
        );
        let path = dir.path().join("planes/main/layers/0/0_0.jsonc");
        let mut chunk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let objects = chunk["objects"].as_array_mut().unwrap();
        for index in 0..9 {
            objects.push(json!({"uid": format!("t_{index}"), "at": [index, 10],
                "proto": "marker", "layer": "item"}));
        }
        for index in 0..4 {
            objects.push(json!({"uid": format!("p_{index}"), "at": [index, 11],
                "proto": "marker", "layer": "item", "portal": {"layer": 0, "at": [0, 10]}}));
        }
        objects.push(json!({"uid": long, "at": [0, 12], "proto": "marker", "layer": "item"}));
        let held: Vec<Value> = ["a", "b", "c", "d"]
            .iter()
            .map(|id| json!({"uid": format!("held_{id}"), "proto": "marker"}))
            .collect();
        objects.push(
            json!({"uid": "holder", "at": [0, 13], "proto": "marker", "layer": "item",
            "inventory": held}),
        );
        fs::write(&path, serde_json::to_vec_pretty(&chunk).unwrap()).unwrap();
        let world = tilewright_source::load(dir.path()).unwrap();

        let uids: Vec<String> = (0..9).map(|index| format!("t_{index}")).collect();
        let lines = warnings(
            &world,
            &removals(&uids.iter().map(String::as_str).collect::<Vec<_>>()),
        );
        assert_eq!(
            lines.iter().filter(|line| line.starts_with("Uid")).count(),
            MAXIMUM_DESCRIBED
        );
        assert!(!lines.iter().any(|line| line.contains("t_8")));
        assert_eq!(
            lines.last().unwrap(),
            "Further deletions are not described here."
        );
        assert!(
            lines[0].starts_with("Warning: portal p_0, portal p_1, portal p_2, 1 more target "),
            "{lines:?}"
        );

        let lines = warnings(&world, &removals(&[&long]));
        let shown: String = long.chars().take(MAXIMUM_NAME_CHARS - 1).collect();
        assert_eq!(
            lines,
            [format!(
                "Uid {shown}… is removed with the object; do not reuse it for other objects."
            )]
        );

        let lines = warnings(&world, &removals(&["holder"]));
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].contains("holds 4 inventory objects"));
        assert!(
            lines[1].starts_with("Uids holder, held_a, held_b, 2 more are removed"),
            "{lines:?}"
        );
    }
}
