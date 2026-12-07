// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A styled road through the editing server (decisions/0019-draw-road.md):
//! on a temporary copy of the neutral sample with flat ground, a height
//! range, movement limits and two road styles, the `catalog` tool lists
//! the styles, `draw_road` publishes one change of ground and heights that
//! `tile` shows and one `undo` reverses, and the refusals reach the agent
//! with their codes. Linux only, as the sandbox server tests are.
#![cfg(target_os = "linux")]

mod common;

use common::{Layout, edit_json};
use serde_json::{Value, json};

/// Flat ground at 2 in chunk `0_0`, the range -8 to 8, steps of at most
/// 1, the palette `speckle` and two styles: `cobble` (sand, radius 0, a
/// grass bank 1 wide, grade) and `trail` (a speckle centre, radius 1).
fn styled(world: &std::path::Path) {
    let rows = vec![vec![2_i64; 32]; 32];
    edit_json(world, "planes/main/layers/0/0_0.jsonc", |chunk| {
        chunk["terrain"]["height"] = json!({ "rows": rows });
    });
    edit_json(world, "preview.jsonc", |catalog| {
        catalog["editing"]["heights"] = json!({"min": -8, "max": 8});
        catalog["editing"]["palettes"] = json!([{"name": "speckle", "grid": "floor",
            "entries": [{"value": "grass", "weight": 1}, {"value": "sand", "weight": 1}]}]);
        catalog["editing"]["road_styles"] = json!([
            {"name": "cobble", "grid": "floor", "center": {"value": "sand"}, "radius": 0,
                "bank": {"value": "grass", "width": 1}, "heights": "grade"},
            {"name": "trail", "grid": "floor", "center": {"palette": "speckle"}, "radius": 1},
        ]);
    });
    edit_json(world, "profile/profile.jsonc", |profile| {
        profile["movement"] = json!({"max_step": 1, "fall_unit": 4});
    });
}

fn tile(
    client: &mut common::Client<tilewright_editor_recovery::DurableRecovery>,
    x: i64,
    y: i64,
) -> (Value, i64) {
    let tile = client.call(
        "tile",
        &json!({"plane": "main", "layer": 0, "x": x, "y": y}),
    );
    let tile = tile.ok();
    let ground = tile["ground"].as_array().unwrap().clone();
    let floor = ground.iter().find(|grid| grid["grid"] == "floor").unwrap();
    (
        floor.get("value").cloned().unwrap_or(Value::Null),
        tile["height"].as_i64().unwrap(),
    )
}

#[test]
fn an_agent_lists_the_styles_draws_a_road_and_undoes_it() {
    let layout = Layout::new(styled);
    let mut client = layout.open(None);
    let catalog = client.simple("catalog");
    assert_eq!(
        catalog.ok()["road_styles"],
        json!([
            {"name": "cobble", "grid": "floor", "center": {"value": "sand"}, "radius": 0,
                "bank": {"value": "grass", "width": 1}, "heights": "grade"},
            {"name": "trail", "grid": "floor", "center": {"palette": "speckle"}, "radius": 1,
                "bank": null, "heights": "none"},
        ])
    );
    // Along row 2 from (0, 2) at 2 to (6, 2) at 8, then down to (6, 5) at
    // 8: written with floats, as a client may, and with by_terrain false.
    let road = json!({"kind": "draw_road", "plane": "main", "layer": 0,
        "points": [[0, 2], [6.0, 2], [6, 5]], "heights": [2, 8.0, 8], "style": "cobble",
        "radius": null, "seed": null, "check_walkable": true, "by_terrain": false});
    let edited = client.edit(road);
    assert_eq!(edited.ok()["state"]["undo"], 1);
    for x in 0..=6 {
        assert_eq!(tile(&mut client, x, 2), (json!("sand"), 2 + x), "({x}, 2)");
    }
    for y in 3..=5 {
        assert_eq!(tile(&mut client, 6, y), (json!("sand"), 8), "(6, {y})");
    }
    // The bank is grass, and its heights are untouched.
    assert_eq!(tile(&mut client, 3, 1), (json!("grass"), 2));
    assert_eq!(tile(&mut client, 5, 4), (json!("grass"), 2));
    // One undo removes the whole road.
    client.simple("undo").ok();
    assert_eq!(tile(&mut client, 4, 2).1, 2);
    assert_eq!(client.simple("status").ok()["state"]["undo"], 0);
}

#[test]
fn the_refusals_reach_the_agent_with_their_codes() {
    let layout = Layout::new(styled);
    let mut client = layout.open(None);
    let road = |members: Value| {
        let mut action = json!({"kind": "draw_road", "plane": "main", "layer": 0,
            "points": [[0, 2], [6, 2]], "heights": [2, 4], "style": "cobble",
            "radius": null, "seed": null});
        for (key, value) in members.as_object().unwrap() {
            action[key] = value.clone();
        }
        action
    };
    client
        .edit(road(json!({"style": "gravel"})))
        .refused("grant.missing");
    client
        .edit(road(json!({"style": "trail", "heights": null})))
        .refused("input.invalid");
    client
        .edit(road(json!({"points": [[0, 2], [8, 2]]})))
        .refused("scope.outside_view");
    client
        .edit(road(json!({"heights": null})))
        .refused("input.invalid");
    client
        .edit(road(json!({"heights": [2, 9]})))
        .refused("grant.missing");
    let steep = client.edit(road(
        json!({"points": [[0, 2], [3, 2]], "heights": [2, 8], "check_walkable": true}),
    ));
    let refusal = steep.refused("target.unsupported");
    assert!(
        refusal["message"]
            .as_str()
            .unwrap()
            .starts_with("road too steep to walk"),
        "{refusal}"
    );
    // The form's own rules.
    client
        .edit(road(
            json!({"points": [[0, 2], [0, 2], [6, 2]], "heights": [2, 2, 4]}),
        ))
        .refused("action.invalid");
    client
        .edit(road(json!({"heights": [2]})))
        .refused("action.invalid");
    client
        .edit(road(json!({"radius": 9})))
        .refused("action.invalid");
    client
        .edit(road(json!({"walkable": true})))
        .refused("action.invalid");
    // A palette style draws from its seed.
    client
        .edit(road(json!({"style": "trail", "heights": null, "seed": 11})))
        .ok();
    assert_eq!(client.simple("status").ok()["state"]["undo"], 1);
}
