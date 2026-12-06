// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A ramp through the editing server (decisions/0015-ramp.md): on a
//! temporary copy of the neutral sample with flat ground, a height range
//! and movement limits, `ramp_heights` publishes one change that `tile`
//! shows and `undo` reverses; `check_walkable` refuses a ramp too steep to
//! walk, and `false` is the ramp without it. Linux only, as the sandbox
//! server tests are.
#![cfg(target_os = "linux")]

mod common;

use common::{Layout, edit_json};
use serde_json::json;

/// Flat ground at 0 in chunk `0_0`, the range -8 to 8 and steps of at most
/// 1.
fn flat(world: &std::path::Path) {
    let rows = vec![vec![0_i64; 32]; 32];
    edit_json(world, "planes/main/layers/0/0_0.jsonc", |chunk| {
        chunk["terrain"]["height"] = json!({ "rows": rows });
    });
    edit_json(world, "preview.jsonc", |catalog| {
        catalog["editing"]["heights"] = json!({"min": -8, "max": 8});
    });
    edit_json(world, "profile/profile.jsonc", |profile| {
        profile["movement"] = json!({"max_step": 1, "fall_unit": 4});
    });
}

fn tile_height(
    client: &mut common::Client<tilewright_editor_recovery::DurableRecovery>,
    x: i64,
    y: i64,
) -> i64 {
    client
        .call(
            "tile",
            &json!({"plane": "main", "layer": 0, "x": x, "y": y}),
        )
        .ok()["height"]
        .as_i64()
        .unwrap()
}

#[test]
fn an_agent_draws_a_ramp_checks_it_and_undoes_it() {
    let layout = Layout::new(flat);
    let mut client = layout.open(None);
    // Across the 8 x 6 view, (0, 2) at 0 to (7, 2) at 7, radius 1: rows 1
    // to 3 each rise 1 a tile. Written with floats, as a client may.
    let ramp = json!({"kind": "ramp_heights", "plane": "main", "layer": 0, "from": [0, 2], "to": [7.0, 2],
        "radius": 1.0, "from_height": 0, "to_height": 7.0, "check_walkable": true});
    let edited = client.edit(ramp);
    assert_eq!(edited.ok()["state"]["undo"], 1);
    for y in 1..=3 {
        for x in 0..8 {
            assert_eq!(tile_height(&mut client, x, y), x, "({x}, {y})");
        }
    }
    assert_eq!(tile_height(&mut client, 3, 0), 0);
    assert_eq!(tile_height(&mut client, 3, 4), 0);
    // Steeper than max_step 1: refused with check_walkable, drawn without.
    let steep = |check: bool| {
        json!({"kind": "ramp_heights", "plane": "main", "layer": 0, "from": [0, 5], "to": [3, 5],
            "radius": 0, "from_height": 0, "to_height": 6, "check_walkable": check})
    };
    let refused = client.edit(steep(true));
    let refusal = refused.refused("target.unsupported");
    assert!(
        refusal["message"]
            .as_str()
            .unwrap()
            .contains("with its ends at least 6 tiles apart along x or y it would pass"),
        "{refusal}"
    );
    client.edit(steep(false)).ok();
    assert_eq!(tile_height(&mut client, 3, 5), 6);
    assert_eq!(tile_height(&mut client, 1, 5), 2);
    // Undo restores the ground; the first ramp stays.
    client.simple("undo").ok();
    assert_eq!(tile_height(&mut client, 3, 5), 0);
    assert_eq!(tile_height(&mut client, 3, 2), 3);
    // Outside the range, outside the view, one point twice.
    client
        .edit(json!({"kind": "ramp_heights", "plane": "main", "layer": 0, "from": [0, 0], "to": [3, 0], "radius": 0, "from_height": 0, "to_height": 9}))
        .refused("grant.missing");
    client
        .edit(json!({"kind": "ramp_heights", "plane": "main", "layer": 0, "from": [0, 0], "to": [8, 0], "radius": 0, "from_height": 0, "to_height": 1}))
        .refused("scope.outside_view");
    client
        .edit(json!({"kind": "ramp_heights", "plane": "main", "layer": 0, "from": [1, 1], "to": [1, 1], "radius": 0, "from_height": 0, "to_height": 1}))
        .refused("action.invalid");
    // A ramp has no walkable.
    client
        .edit(json!({"kind": "ramp_heights", "plane": "main", "layer": 0, "from": [0, 0], "to": [3, 0], "radius": 0, "from_height": 0, "to_height": 1, "walkable": true}))
        .refused("action.invalid");
    assert_eq!(client.simple("status").ok()["state"]["undo"], 1);
}

#[test]
fn without_movement_limits_the_check_is_refused() {
    let layout = Layout::new(|world: &std::path::Path| {
        flat(world);
        edit_json(world, "profile/profile.jsonc", |profile| {
            profile.as_object_mut().unwrap().remove("movement");
        });
    });
    let mut client = layout.open(None);
    let ramp = |check: bool| {
        json!({"kind": "ramp_heights", "plane": "main", "layer": 0, "from": [0, 0], "to": [4, 0],
            "radius": 0, "from_height": 0, "to_height": 2, "check_walkable": check})
    };
    client.edit(ramp(true)).refused("target.unsupported");
    client.edit(ramp(false)).ok();
    assert_eq!(tile_height(&mut client, 2, 0), 1);
}
