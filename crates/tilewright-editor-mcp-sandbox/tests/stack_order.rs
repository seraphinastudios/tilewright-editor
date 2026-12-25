// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Draw-order editing through the editing server
//! (decisions/0024-stack-picking.md): `reorder` and `set_sub_layer` each
//! publish one change, `stack` shows what is in front afterwards, and
//! `undo` restores the order. The engine's refusals and the form's faults
//! are refused by code. Linux only, as the sandbox server tests are.
#![cfg(target_os = "linux")]

mod common;

use common::{Layout, edit_json};
use serde_json::{Value, json};
use tilewright_editor_recovery::DurableRecovery;

/// On tile (5, 3): two crates and a stone on sub-layer 0 and a lamp, which
/// the catalog no longer grants, on sub-layer 2.
fn pile(world: &std::path::Path) {
    edit_json(world, "planes/main/layers/0/0_0.jsonc", |chunk| {
        let objects = chunk["objects"].as_array_mut().unwrap();
        for (uid, proto, sub_layer) in [
            ("crate_a", "crate", 0),
            ("crate_b", "crate", 0),
            ("lamp_1", "lamp", 2),
            ("stone_1", "stone", 0),
        ] {
            objects.push(json!({"uid": uid, "at": [5, 3], "proto": proto, "layer": "item", "sub_layer": sub_layer}));
        }
    });
    edit_json(world, "preview.jsonc", |catalog| {
        catalog["editing"]["objects"]
            .as_array_mut()
            .unwrap()
            .retain(|grant| grant["proto"] != "lamp");
    });
}

/// The uids drawn at the bottom middle of tile (5, 3), front to back.
fn drawn(client: &mut common::Client<DurableRecovery>) -> Vec<String> {
    client
        .call("stack", &json!({"pixel": [5 * 32 + 16, 3 * 32 + 22]}))
        .ok()["stack"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["uid"].as_str().map(str::to_owned))
        .collect()
}

fn reorder(uid: &str, to: &str) -> Value {
    json!({"kind": "reorder", "uid": uid, "to": to})
}

fn sub_layer(uid: &str, sub_layer: &Value) -> Value {
    json!({"kind": "set_sub_layer", "uid": uid, "sub_layer": sub_layer})
}

#[test]
fn an_agent_reorders_a_stack_and_undoes_it() {
    let layout = Layout::new(pile);
    let mut client = layout.open(None);
    let start = ["lamp_1", "stone_1", "crate_b", "crate_a"];
    assert_eq!(drawn(&mut client), start);
    for (action, expected) in [
        (
            reorder("crate_a", "up"),
            ["lamp_1", "stone_1", "crate_a", "crate_b"],
        ),
        (
            reorder("crate_a", "top"),
            ["lamp_1", "crate_a", "stone_1", "crate_b"],
        ),
        (
            reorder("stone_1", "down"),
            ["lamp_1", "crate_b", "stone_1", "crate_a"],
        ),
        (
            reorder("stone_1", "bottom"),
            ["lamp_1", "crate_b", "crate_a", "stone_1"],
        ),
        (
            sub_layer("crate_a", &json!(3)),
            ["crate_a", "lamp_1", "stone_1", "crate_b"],
        ),
        // A whole float, as a client may write one.
        (
            sub_layer("stone_1", &json!(-1.0)),
            ["lamp_1", "crate_b", "crate_a", "stone_1"],
        ),
    ] {
        let edited = client.edit(action.clone());
        assert_eq!(edited.ok()["state"]["undo"], 1, "{action}");
        assert_eq!(drawn(&mut client), expected, "{action}");
        client.simple("undo").ok();
        assert_eq!(drawn(&mut client), start, "{action}");
    }
}

#[test]
fn a_refused_order_says_why_by_code() {
    let layout = Layout::new(pile);
    let mut client = layout.open(None);
    for (action, code) in [
        (reorder("stone_1", "up"), "change.none"),
        (reorder("crate_a", "bottom"), "change.none"),
        (sub_layer("crate_a", &json!(0)), "change.none"),
        (reorder("lamp_1", "down"), "grant.missing"),
        (sub_layer("lamp_1", &json!(0)), "grant.missing"),
        (reorder("nobody", "up"), "target.unknown"),
        (reorder("crate_a", "front"), "action.invalid"),
        (sub_layer("crate_a", &json!(32_768)), "action.invalid"),
        (sub_layer("crate_a", &json!(1.5)), "action.invalid"),
        (
            json!({"kind": "reorder", "uid": "crate_a", "to": "up", "sub_layer": 1}),
            "action.invalid",
        ),
    ] {
        client.edit(action).refused(code);
    }
    // The reason names what lies beyond the group.
    let refused = client.edit(reorder("stone_1", "top"));
    assert!(
        refused.line.contains("Above it: sub-layer 2"),
        "{}",
        refused.line
    );
    let mut stale = reorder("crate_a", "up");
    stale["expected"] = json!("0".repeat(64));
    client
        .call("edit", &json!({ "action": stale }))
        .refused("revision.stale");
    assert_eq!(
        drawn(&mut client),
        ["lamp_1", "stone_1", "crate_b", "crate_a"]
    );
}
