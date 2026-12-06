// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Matching by terrain through the editing server
//! (decisions/0016-by-terrain.md): on a temporary copy of the neutral
//! sample whose grass terrain has the variant `grass_edge_15`, painted at
//! (1, 1), `paint_stroke` and `fill_terrain` with `by_terrain: true` keep
//! the variant on a repaint and cover it in a fill, each as one change
//! that `tile` shows and `undo` reverses; `false` is the action without the
//! member, and the member is refused off the terrain layer. Linux only, as
//! the sandbox server tests are.
#![cfg(target_os = "linux")]

mod common;

use common::{Layout, edit_json};
use serde_json::{Value, json};

const VARIANT: &str = "grass_edge_15";

fn variant(world: &std::path::Path) {
    edit_json(world, "profile/transitions.jsonc", |transitions| {
        transitions["terrains"][1]["protos"] = json!(["grass", VARIANT]);
    });
    edit_json(world, "preview.jsonc", |catalog| {
        catalog["editing"]["terrain"] = json!([
            {"grid": "floor", "values": ["grass", "sand", VARIANT]},
            {"grid": "edge", "values": ["grass_edge_1"]},
        ]);
    });
    edit_json(world, "planes/main/layers/0/0_0.jsonc", |chunk| {
        let floor = &mut chunk["terrain"]["floor"];
        floor["palette"]["v"] = json!(VARIANT);
        floor["rows"][1] = json!(format!("{:.<32}", "gvggssss"));
    });
}

fn floor(
    client: &mut common::Client<tilewright_editor_recovery::DurableRecovery>,
    x: i64,
    y: i64,
) -> Value {
    let tile = client.call(
        "tile",
        &json!({"plane": "main", "layer": 0, "x": x, "y": y}),
    );
    let ground = tile.ok()["ground"].as_array().unwrap().clone();
    let floor = ground.iter().find(|grid| grid["grid"] == "floor").unwrap();
    floor.get("value").cloned().unwrap_or(Value::Null)
}

fn stroke(by_terrain: &Value) -> Value {
    json!({"kind": "paint_stroke", "plane": "main", "layer": 0, "grid": "floor",
        "cells": [[0, 1], [1, 1], [2, 1], [4, 1]], "proto": "grass", "by_terrain": by_terrain})
}

fn fill(by_terrain: &Value) -> Value {
    json!({"kind": "fill_terrain", "plane": "main", "layer": 0, "grid": "floor",
        "x": 0, "y": 0, "proto": "sand", "contiguous": true, "by_terrain": by_terrain})
}

#[test]
fn an_agent_paints_and_fills_by_terrain_and_undoes_it() {
    let layout = Layout::new(variant);
    let mut client = layout.open(None);
    assert_eq!(floor(&mut client, 1, 1), json!(VARIANT));
    // A repaint of grass by terrain keeps the variant and paints the sand.
    client.edit(stroke(&json!(true))).ok();
    assert_eq!(floor(&mut client, 1, 1), json!(VARIANT));
    assert_eq!(floor(&mut client, 4, 1), json!("grass"));
    client.simple("undo").ok();
    assert_eq!(floor(&mut client, 4, 1), json!("sand"));
    // `false` is the stroke without the member: by raw value, the variant
    // is overwritten.
    client.edit(stroke(&json!(false))).ok();
    assert_eq!(floor(&mut client, 1, 1), json!("grass"));
    client.simple("undo").ok();
    assert_eq!(floor(&mut client, 1, 1), json!(VARIANT));
    // A fill by terrain covers the variant; by raw value it leaves a hole.
    client.edit(fill(&json!(false))).ok();
    assert_eq!(floor(&mut client, 1, 1), json!(VARIANT));
    assert_eq!(floor(&mut client, 0, 0), json!("sand"));
    client.simple("undo").ok();
    let edited = client.edit(fill(&json!(true)));
    assert_eq!(edited.ok()["state"]["undo"], 1);
    assert_eq!(floor(&mut client, 1, 1), json!("sand"));
    assert_eq!(floor(&mut client, 3, 5), json!("sand"));
    // Undo restores the variant; redo the fill.
    client.simple("undo").ok();
    assert_eq!(floor(&mut client, 1, 1), json!(VARIANT));
    assert_eq!(floor(&mut client, 0, 0), json!("grass"));
    client.simple("redo").ok();
    assert_eq!(floor(&mut client, 1, 1), json!("sand"));
    client.simple("undo").ok();
    // Off the terrain layer, and on kinds that do not take it.
    client
        .edit(
            json!({"kind": "paint_stroke", "plane": "main", "layer": 0, "grid": "edge",
            "cells": [[0, 0]], "proto": "grass_edge_1", "by_terrain": true}),
        )
        .refused("input.invalid");
    client
        .edit(
            json!({"kind": "paint", "plane": "main", "layer": 0, "grid": "floor",
            "x": 0, "y": 0, "proto": "sand", "by_terrain": true}),
        )
        .refused("action.invalid");
    client
        .edit(
            json!({"kind": "scatter_terrain", "plane": "main", "layer": 0, "grid": "floor",
            "cells": [[0, 0]], "palette": "speckle", "seed": 1, "by_terrain": true}),
        )
        .refused("action.invalid");
    client.edit(fill(&json!("true"))).refused("action.invalid");
    assert_eq!(client.simple("status").ok()["state"]["undo"], 0);
}

#[test]
fn without_transitions_by_terrain_is_refused() {
    let layout = Layout::new(|world: &std::path::Path| {
        variant(world);
        edit_json(world, "profile/profile.jsonc", |profile| {
            profile.as_object_mut().unwrap().remove("transitions");
        });
    });
    let mut client = layout.open(None);
    client.edit(stroke(&json!(true))).refused("input.invalid");
    client.edit(fill(&json!(true))).refused("input.invalid");
    client.edit(fill(&json!(false))).ok();
    assert_eq!(floor(&mut client, 0, 0), json!("sand"));
}
