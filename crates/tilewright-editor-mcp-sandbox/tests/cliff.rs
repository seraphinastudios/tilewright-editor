// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A cliff through the editing server (decisions/0017-cliff.md): on a
//! temporary copy of the neutral sample with flat ground, a height range
//! and movement limits, `cliff_heights` publishes one change that `tile`
//! shows and `undo` reverses; a drop within `max_step` is refused as a
//! step, and a cliff takes neither `walkable` nor `check_walkable`. Linux
//! only, as the sandbox server tests are.
#![cfg(target_os = "linux")]

mod common;

use common::{Layout, edit_json};
use serde_json::json;

/// Flat ground at 0 in chunk `0_0`, the range -8 to 8 and steps of at most
/// 2.
fn flat(world: &std::path::Path) {
    let rows = vec![vec![0_i64; 32]; 32];
    edit_json(world, "planes/main/layers/0/0_0.jsonc", |chunk| {
        chunk["terrain"]["height"] = json!({ "rows": rows });
    });
    edit_json(world, "preview.jsonc", |catalog| {
        catalog["editing"]["heights"] = json!({"min": -8, "max": 8});
    });
    edit_json(world, "profile/profile.jsonc", |profile| {
        profile["movement"] = json!({"max_step": 2, "fall_unit": 4});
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
fn an_agent_draws_a_cliff_and_undoes_it() {
    let layout = Layout::new(flat);
    let mut client = layout.open(None);
    // Across the 8 x 6 view, (0, 2) to (7, 2), radius 1, dropping right
    // (toward growing y): row 1 and the line's row 2 rise to 5, row 3
    // drops to -3. Written with floats, as a client may.
    let cliff = json!({"kind": "cliff_heights", "plane": "main", "layer": 0, "from": [0, 2], "to": [7.0, 2],
        "radius": 1.0, "drop": "right", "top": 5.0, "bottom": -3});
    let edited = client.edit(cliff);
    assert_eq!(edited.ok()["state"]["undo"], 1);
    for x in 0..8 {
        assert_eq!(tile_height(&mut client, x, 1), 5, "({x}, 1)");
        assert_eq!(tile_height(&mut client, x, 2), 5, "({x}, 2)");
        assert_eq!(tile_height(&mut client, x, 3), -3, "({x}, 3)");
        assert_eq!(tile_height(&mut client, x, 0), 0, "({x}, 0)");
        assert_eq!(tile_height(&mut client, x, 4), 0, "({x}, 4)");
    }
    // Dropping left on the next rows down: (0, 5) to (7, 5) faces east, so
    // row 4 drops.
    client
        .edit(json!({"kind": "cliff_heights", "plane": "main", "layer": 0, "from": [0, 5], "to": [7, 5],
            "radius": 1, "drop": "left", "top": 8, "bottom": 1}))
        .ok();
    assert_eq!(tile_height(&mut client, 4, 4), 1);
    assert_eq!(tile_height(&mut client, 4, 5), 8);
    // Undo restores the ground; the first cliff stays.
    client.simple("undo").ok();
    assert_eq!(tile_height(&mut client, 4, 4), 0);
    assert_eq!(tile_height(&mut client, 4, 3), -3);
    // A drop of at most max_step 2 is a step.
    let step = client.edit(
        json!({"kind": "cliff_heights", "plane": "main", "layer": 0, "from": [0, 0], "to": [3, 0],
        "radius": 1, "drop": "left", "top": 2, "bottom": 0}),
    );
    let refusal = step.refused("target.unsupported");
    assert!(
        refusal["message"]
            .as_str()
            .unwrap()
            .ends_with("that is a step; use Flatten"),
        "{refusal}"
    );
    // Outside the range, outside the view, one point twice, top not above
    // bottom, a side that is not one.
    let refused = |client: &mut common::Client<_>, changes: serde_json::Value, code: &str| {
        let mut action = json!({"kind": "cliff_heights", "plane": "main", "layer": 0, "from": [0, 0], "to": [3, 0],
            "radius": 1, "drop": "left", "top": 6, "bottom": 0});
        for (key, value) in changes.as_object().unwrap() {
            action[key] = value.clone();
        }
        client.edit(action).refused(code);
    };
    refused(&mut client, json!({"top": 9}), "grant.missing");
    refused(&mut client, json!({"to": [8, 0]}), "scope.outside_view");
    refused(&mut client, json!({"to": [0, 0]}), "action.invalid");
    refused(&mut client, json!({"bottom": 6}), "action.invalid");
    refused(&mut client, json!({"drop": "down"}), "action.invalid");
    refused(&mut client, json!({"radius": 0}), "action.invalid");
    // A cliff has neither walkable nor check_walkable, either value.
    for member in ["walkable", "check_walkable"] {
        for value in [true, false] {
            refused(&mut client, json!({ member: value }), "action.invalid");
        }
    }
    assert_eq!(client.simple("status").ok()["state"]["undo"], 1);
}

#[test]
fn without_movement_limits_any_drop_is_a_cliff() {
    let layout = Layout::new(|world: &std::path::Path| {
        flat(world);
        edit_json(world, "profile/profile.jsonc", |profile| {
            profile.as_object_mut().unwrap().remove("movement");
        });
    });
    let mut client = layout.open(None);
    client
        .edit(json!({"kind": "cliff_heights", "plane": "main", "layer": 0, "from": [0, 0], "to": [4, 0],
            "radius": 1, "drop": "right", "top": 1, "bottom": 0}))
        .ok();
    assert_eq!(tile_height(&mut client, 2, 0), 1);
}
