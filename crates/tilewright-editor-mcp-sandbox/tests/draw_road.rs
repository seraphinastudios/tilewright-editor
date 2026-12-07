// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A styled road through the editing server (decisions/0019-draw-road.md):
//! on a temporary copy of the neutral sample with flat ground, a height
//! range, movement limits and two road styles, the `catalog` tool lists
//! the styles, `draw_road` publishes one change of ground and heights that
//! `tile` shows and one `undo` reverses, and the refusals reach the agent
//! with their codes. A style with walls (decisions/0020-road-walls.md) is
//! listed with its table, places its pieces in the same change, reports
//! their uids as `applied.placed`, and each piece is removable alone.
//! Linux only, as the sandbox server tests are.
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
                "bank": {"value": "grass", "width": 1}, "heights": "grade", "walls": null},
            {"name": "trail", "grid": "floor", "center": {"palette": "speckle"}, "radius": 1,
                "bank": null, "heights": "none", "walls": null},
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

/// The wall table of `fence`: straight runs along x a lamp, along y a
/// bush, every other mask a crate.
fn fence_pieces() -> Value {
    Value::Object(
        (1..=15u8)
            .map(|mask| {
                let proto = match mask {
                    10 => "lamp",
                    5 => "bush",
                    _ => "crate",
                };
                (mask.to_string(), json!(proto))
            })
            .collect(),
    )
}

#[test]
fn a_walled_road_reports_its_pieces_and_each_is_removable() {
    let layout = Layout::new(|world| {
        edit_json(world, "preview.jsonc", |catalog| {
            catalog["editing"]["road_styles"] = json!([
                {"name": "fence", "grid": "floor", "center": {"value": "sand"}, "radius": 1,
                    "walls": {"pieces": fence_pieces()}},
            ]);
        });
    });
    let mut client = layout.open(None);
    let catalog = client.simple("catalog");
    assert_eq!(
        catalog.ok()["road_styles"][0]["walls"],
        json!({"pieces": fence_pieces()})
    );
    // Along row 2 through marker_1 at (3, 2), then down column 5.
    let road = json!({"kind": "draw_road", "plane": "main", "layer": 0,
        "points": [[1, 2], [5, 2], [5, 5]], "heights": null, "style": "fence",
        "radius": null, "seed": null});
    let edited = client.edit(road.clone());
    let published = edited.ok();
    assert_eq!(published["state"]["undo"], 1);
    assert_eq!(
        published["warnings"][0],
        "Warning: 1 of the 8 new wall pieces lands on a tile that already holds an object; each is added on top."
    );
    let uids: Vec<String> = published["applied"]["placed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|uid| uid.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(uids.len(), 8);
    assert!(uids.iter().all(|uid| uid.starts_with("o.")));
    let top = |client: &mut common::Client<_>, x: i64, y: i64| {
        let objects = client
            .call(
                "tile",
                &json!({"plane": "main", "layer": 0, "x": x, "y": y}),
            )
            .ok()["objects"]
            .clone();
        objects
            .as_array()
            .unwrap()
            .iter()
            .map(|object| {
                (
                    object["proto"].as_str().unwrap().to_owned(),
                    object["uid"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect::<Vec<_>>()
    };
    // Tiles in increasing x, then y: the uids in that order.
    let expected = [
        ([1, 2], "crate"),
        ([2, 2], "lamp"),
        ([3, 2], "lamp"),
        ([4, 2], "lamp"),
        ([5, 2], "crate"),
        ([5, 3], "bush"),
        ([5, 4], "bush"),
        ([5, 5], "crate"),
    ];
    for (([x, y], proto), uid) in expected.iter().zip(&uids) {
        let objects = top(&mut client, *x, *y);
        assert_eq!(
            objects.last(),
            Some(&((*proto).to_owned(), uid.clone())),
            "({x}, {y})"
        );
    }
    assert_eq!(top(&mut client, 3, 2)[0].1, "marker_1");
    // One piece alone is removable by its uid.
    client.edit(json!({"kind": "remove", "uid": uids[3]})).ok();
    assert!(top(&mut client, 4, 2).is_empty());
    assert_eq!(top(&mut client, 2, 2).len(), 1);
    // Undoing the removal and then the road leaves the tiles as they were.
    client.simple("undo").ok();
    client.simple("undo").ok();
    assert!(top(&mut client, 1, 2).is_empty());
    assert_eq!(
        top(&mut client, 3, 2),
        [("marker".to_owned(), "marker_1".to_owned())]
    );
    // Redrawn over its own pieces it skips them all, and its centre is
    // already sand: nothing to change.
    client.simple("redo").ok();
    let again = client.edit(road);
    let refusal = again.refused("change.none");
    assert!(
        refusal["message"]
            .as_str()
            .unwrap()
            .ends_with("and all 8 wall tiles already hold a piece of this style"),
        "{refusal}"
    );
}

/// The largest wall a road places, 1,024 pieces, fits in one reply: every
/// uid is listed in `applied.placed`.
#[test]
fn the_largest_wall_reports_every_uid_in_one_reply() {
    let layout = Layout::new(|world| {
        edit_json(world, "preview.jsonc", |catalog| {
            catalog["view"]["bounds"] = json!([0, 0, 32, 32]);
            catalog["editing"]["road_styles"] = json!([
                {"name": "fence", "grid": "floor", "center": {"value": "sand"}, "radius": 1,
                    "walls": {"pieces": fence_pieces()}},
            ]);
        });
    });
    let mut client = layout.open(None);
    let points: Vec<Value> = (0..32)
        .flat_map(|y| {
            if y % 2 == 0 {
                [json!([0, y]), json!([31, y])]
            } else {
                [json!([31, y]), json!([0, y])]
            }
        })
        .collect();
    let road = json!({"kind": "draw_road", "plane": "main", "layer": 0,
        "points": points, "heights": null, "style": "fence", "radius": null, "seed": null});
    let edited = client.edit(road);
    let published = edited.ok();
    let placed = published["applied"]["placed"].as_array().unwrap();
    assert_eq!(placed.len(), 1024);
    assert_eq!(published["state"]["undo"], 1);
}
