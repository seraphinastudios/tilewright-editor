// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Area object removal through the editing server
//! (decisions/0018-remove-objects.md): `remove_objects` publishes one
//! change that removes every granted object on the covered tiles, objects
//! without a uid included, `tile` shows the tiles cleared, the first warning
//! sums the removal up, and `undo` restores every object. The filter, the
//! cap's refusal and the form's faults are refused as the ADR says. Linux
//! only, as the sandbox server tests are.
#![cfg(target_os = "linux")]

mod common;

use common::{Layout, edit_json};
use serde_json::{Value, json};

/// Two more objects on `marker_2`'s tile (1, 4): a bush without a uid and a
/// crate, which the catalog no longer grants; and a lamp without a uid on
/// (2, 4).
fn crowded(world: &std::path::Path) {
    edit_json(world, "planes/main/layers/0/0_0.jsonc", |chunk| {
        let objects = chunk["objects"].as_array_mut().unwrap();
        objects.push(json!({"at": [1, 4], "proto": "bush", "layer": "item"}));
        objects.push(json!({"uid": "crate_1", "at": [1, 4], "proto": "crate", "layer": "item"}));
        objects.push(json!({"at": [2, 4], "proto": "lamp", "layer": "item"}));
    });
    edit_json(world, "preview.jsonc", |catalog| {
        catalog["editing"]["objects"]
            .as_array_mut()
            .unwrap()
            .retain(|grant| grant["proto"] != "crate");
    });
}

fn protos_on(
    client: &mut common::Client<tilewright_editor_recovery::DurableRecovery>,
    x: i64,
    y: i64,
) -> Vec<String> {
    client
        .call(
            "tile",
            &json!({"plane": "main", "layer": 0, "x": x, "y": y}),
        )
        .ok()["objects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|object| object["proto"].as_str().unwrap().to_owned())
        .collect()
}

fn removal(cells: Value, protos: Value) -> Value {
    let mut action = json!({"kind": "remove_objects", "plane": "main", "layer": 0});
    action["cells"] = cells;
    action["protos"] = protos;
    action
}

#[test]
fn an_agent_clears_an_area_and_undoes_it() {
    let layout = Layout::new(crowded);
    let mut client = layout.open(None);
    assert_eq!(protos_on(&mut client, 1, 4), ["marker", "bush", "crate"]);
    // Cells written with whole floats, as a client may.
    let edited = client.edit(removal(json!([[1.0, 4], [2, 4], [3, 2]]), Value::Null));
    let published = edited.ok();
    assert_eq!(published["state"]["undo"], 1);
    assert_eq!(
        published["warnings"][0],
        "Removes 4 objects from 3 tiles: 1 bush, 1 lamp, 2 marker. Freed uids marker_2, marker_1; do not reuse them for other objects."
    );
    assert_eq!(
        published["warnings"][1],
        "1 object on the covered tiles is not granted by the catalog and stays."
    );
    assert_eq!(protos_on(&mut client, 1, 4), ["crate"]);
    assert!(protos_on(&mut client, 2, 4).is_empty());
    assert!(protos_on(&mut client, 3, 2).is_empty());
    // One undo restores all four, in their places.
    client.simple("undo").ok();
    assert_eq!(protos_on(&mut client, 1, 4), ["marker", "bush", "crate"]);
    assert_eq!(protos_on(&mut client, 2, 4), ["lamp"]);
    assert_eq!(protos_on(&mut client, 3, 2), ["marker"]);
    // The filter: only the bush.
    client
        .edit(removal(json!([[1, 4], [2, 4]]), json!(["bush"])))
        .ok();
    assert_eq!(protos_on(&mut client, 1, 4), ["marker", "crate"]);
    assert_eq!(protos_on(&mut client, 2, 4), ["lamp"]);
    let refused = |client: &mut common::Client<_>, action: Value, code: &str| {
        client.edit(action).refused(code);
    };
    // An ungranted prototype in the filter, nothing left to remove, outside
    // the view; the form's faults.
    refused(
        &mut client,
        removal(json!([[1, 4]]), json!(["crate"])),
        "grant.missing",
    );
    refused(
        &mut client,
        removal(json!([[1, 4]]), json!(["lamp"])),
        "change.none",
    );
    refused(
        &mut client,
        removal(json!([[1, 4], [20, 4]]), Value::Null),
        "scope.outside_view",
    );
    refused(
        &mut client,
        removal(json!([[1, 4]]), json!(["marker", "bush"])),
        "action.invalid",
    );
    refused(
        &mut client,
        removal(json!([[1, 4]]), json!([])),
        "action.invalid",
    );
    refused(
        &mut client,
        removal(json!([[2, 4], [1, 4]]), Value::Null),
        "action.invalid",
    );
    let mut without = removal(json!([[1, 4]]), Value::Null);
    without.as_object_mut().unwrap().remove("protos");
    refused(&mut client, without, "action.invalid");
    // The undone removal is gone from the stack; the filtered one is on it.
    assert_eq!(client.simple("status").ok()["state"]["undo"], 1);
}

#[test]
fn more_objects_than_the_cap_are_refused_whole() {
    let layout = Layout::new(|world: &std::path::Path| {
        edit_json(world, "planes/main/layers/0/0_0.jsonc", |chunk| {
            let objects = chunk["objects"].as_array_mut().unwrap();
            for _ in 0..1025 {
                objects.push(json!({"at": [5, 5], "proto": "marker", "layer": "item"}));
            }
        });
    });
    let mut client = layout.open(None);
    let reply = client.edit(removal(json!([[5, 5]]), Value::Null));
    let refusal = reply.refused("input.budget");
    assert_eq!(
        refusal["message"],
        "object removal refused: the covered tiles hold 1025 objects to remove, more than the 1024 one action removes; remove them in smaller areas"
    );
    // Nothing was removed (`tile` lists the first 16).
    assert_eq!(protos_on(&mut client, 5, 5).len(), 16);
    assert_eq!(client.simple("status").ok()["state"]["undo"], 0);
}

/// The example in docs/OFFLINE-PROTOTYPE.md, on the neutral sample as it
/// is.
#[test]
fn the_guides_example_holds() {
    let layout = Layout::new(|_| {});
    let mut client = layout.open(None);
    let edited = client.edit(removal(json!([[0, 3], [1, 4]]), Value::Null));
    let published = edited.ok();
    assert_eq!(
        published["warnings"][0],
        "Removes 2 objects from 2 tiles: 1 gate, 1 marker. Freed uids gate_west, marker_2; do not reuse them for other objects."
    );
    assert!(protos_on(&mut client, 0, 3).is_empty());
    assert!(protos_on(&mut client, 1, 4).is_empty());
    client.simple("undo").ok();
    assert_eq!(protos_on(&mut client, 0, 3), ["gate"]);
    assert_eq!(protos_on(&mut client, 1, 4), ["marker"]);
    let only = client.edit(removal(json!([[0, 3], [1, 4]]), json!(["marker"])));
    assert!(
        only.ok()["warnings"][0]
            .as_str()
            .unwrap()
            .starts_with("Removes 1 object from 1 tile: 1 marker.")
    );
    assert_eq!(protos_on(&mut client, 0, 3), ["gate"]);
    client
        .edit(removal(json!([[0, 3]]), json!(["grass"])))
        .refused("grant.missing");
}

/// `skip_layers` (ADR 0021, E3): the render layers whose objects stay,
/// as the desktop records the layers it hides. The server takes a sorted
/// list of render layers and refuses every other shape; an unknown name
/// is the engine's `target.unknown`.
#[test]
fn an_agent_skips_render_layers_and_bad_skip_lists_are_refused() {
    let layout = Layout::new(|world| {
        crowded(world);
        // marker_2 on (1, 4) moves to a fourth render layer, sys.
        edit_json(world, "profile/profile.jsonc", |profile| {
            profile["render_layers"]
                .as_array_mut()
                .unwrap()
                .push("sys".into());
        });
        edit_json(world, "planes/main/layers/0/0_0.jsonc", |chunk| {
            for object in chunk["objects"].as_array_mut().unwrap() {
                if object["uid"] == "marker_2" {
                    object["layer"] = "sys".into();
                }
            }
        });
    });
    let mut client = layout.open(None);
    let skipping = |layers: Value| {
        let mut action = removal(json!([[1, 4]]), Value::Null);
        action["skip_layers"] = layers;
        action
    };
    let edited = client.edit(skipping(json!(["sys"])));
    let published = edited.ok();
    assert_eq!(
        published["warnings"][1],
        "1 object on a hidden layer stays: it is not drawn, so it is not removed."
    );
    assert_eq!(protos_on(&mut client, 1, 4), ["marker", "crate"]);
    client.simple("undo").ok();
    for (layers, code) in [
        (json!([]), "action.invalid"),
        (json!(["sys", "item"]), "action.invalid"),
        (json!(["sys", "sys"]), "action.invalid"),
        (json!([1]), "action.invalid"),
        (Value::Null, "action.invalid"),
        (json!(["zz"]), "target.unknown"),
    ] {
        client.edit(skipping(layers)).refused(code);
    }
    assert_eq!(protos_on(&mut client, 1, 4), ["marker", "bush", "crate"]);
}
