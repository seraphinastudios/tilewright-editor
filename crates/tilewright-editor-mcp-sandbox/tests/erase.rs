// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Ground erase through the editing server (decisions/0014-erase.md): on a
//! temporary copy of the neutral sample whose `floor` grant has `erase:
//! true`, `catalog` lists the grid under `erase`, and `paint`,
//! `paint_stroke` and `fill_terrain` with `proto: null` each publish one
//! change that `tile` shows and `undo` reverses. Without the grant each is
//! refused with grant.missing. Linux only, as the sandbox server tests are.
#![cfg(target_os = "linux")]

mod common;

use common::{Layout, edit_json};
use serde_json::{Value, json};

fn grant_erase(world: &std::path::Path) {
    edit_json(world, "preview.jsonc", |catalog| {
        catalog["editing"]["terrain"][0]["erase"] = json!(true);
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

/// One erase of each kind, and the cells it empties on the neutral sample
/// (grass at x 0 to 3, sand at x 4 to 7, rows 0 to 5; (6, 4) empty).
fn erases() -> [(Value, Vec<[i64; 2]>); 4] {
    [
        (
            json!({"kind": "paint", "plane": "main", "layer": 0, "grid": "floor", "x": 1, "y": 1, "proto": null}),
            vec![[1, 1]],
        ),
        (
            json!({"kind": "paint_stroke", "plane": "main", "layer": 0, "grid": "floor", "cells": [[0, 0], [5, 4], [6, 4]], "proto": null}),
            vec![[0, 0], [5, 4]],
        ),
        (
            json!({"kind": "fill_terrain", "plane": "main", "layer": 0, "grid": "floor", "x": 4, "y": 0, "proto": null, "contiguous": true}),
            vec![[4, 0], [7, 5], [5, 4]],
        ),
        (
            json!({"kind": "fill_terrain", "plane": "main", "layer": 0, "grid": "floor", "x": 0, "y": 0, "proto": null, "contiguous": false}),
            vec![[0, 0], [3, 5]],
        ),
    ]
}

#[test]
fn an_agent_erases_ground_with_each_kind_and_undoes_it() {
    let layout = Layout::new(grant_erase);
    let mut client = layout.open(None);
    assert_eq!(client.simple("catalog").ok()["erase"], json!(["floor"]));
    let overview = client.simple("overview");
    assert_eq!(
        overview.ok()["catalog"]["grants"]["terrain"][0]["erase"],
        json!(true)
    );
    for (action, cells) in erases() {
        let before: Vec<Value> = cells
            .iter()
            .map(|&[x, y]| floor(&mut client, x, y))
            .collect();
        assert!(before.iter().all(|value| !value.is_null()), "{action}");
        let edited = client.edit(action.clone());
        assert_eq!(edited.ok()["state"]["undo"], 1, "{action}");
        assert_eq!(edited.ok()["warnings"], json!([]), "{action}");
        for &[x, y] in &cells {
            assert_eq!(
                floor(&mut client, x, y),
                Value::Null,
                "{action} at {x}, {y}"
            );
        }
        // The same erase again changes nothing.
        client.edit(action.clone()).refused("change.none");
        client.simple("undo").ok();
        let after: Vec<Value> = cells
            .iter()
            .map(|&[x, y]| floor(&mut client, x, y))
            .collect();
        assert_eq!(after, before, "{action}");
        assert_eq!(client.simple("status").ok()["state"]["undo"], 0);
    }
    // Erasing an empty cell changes nothing.
    client
        .edit(json!({"kind": "paint", "plane": "main", "layer": 0, "grid": "floor", "x": 6, "y": 4, "proto": null}))
        .refused("change.none");
}

#[test]
fn without_the_erase_grant_the_catalog_lists_none_and_every_erase_is_refused() {
    let layout = Layout::new(|_| {});
    let mut client = layout.open(None);
    assert!(client.simple("catalog").ok().get("erase").is_none());
    let overview = client.simple("overview");
    assert!(
        overview.ok()["catalog"]["grants"]["terrain"][0]
            .get("erase")
            .is_none()
    );
    for (action, _) in erases() {
        client.edit(action).refused("grant.missing");
    }
    // A value is painted as before.
    client.edit(common::paint(1, 1, "sand")).ok();
}
