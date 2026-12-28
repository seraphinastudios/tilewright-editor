// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The `edit` tool's input schema, as `tools/list` sends it, against the
//! server: for every action kind, at and past each bound, a missing or
//! extra member and an unknown kind, the schema and the server agree on
//! whether the action has the Action JSON form. The schema is
//! evaluated by a small JSON Schema evaluator of the keywords the schema
//! uses, which refuses any other keyword, so the schema cannot grow a
//! keyword the test does not check. It knows no `oneOf` and no
//! `prefixItems`: the schema uses only keywords draft-07 and 2020-12 read
//! alike.
#![cfg(target_os = "linux")]

mod common;

use common::{Client, Layout, call_line, checked_call, request};
use serde_json::{Value, json};
use tilewright_editor_recovery::DurableRecovery;

/// Whether `value` matches `schema`, for the keywords the editing
/// server's schemas use.
#[allow(clippy::too_many_lines)]
fn matches(schema: &Value, value: &Value) -> bool {
    let Some(keywords) = schema.as_object() else {
        return schema
            .as_bool()
            .expect("a schema is an object or a boolean");
    };
    keywords
        .iter()
        .all(|(keyword, argument)| match keyword.as_str() {
            // Annotations: `default` documents a height edit's `walkable`.
            "description" | "x-world-text" | "default" => true,
            "type" => match argument {
                Value::String(name) => has_type(name, value),
                Value::Array(names) => names
                    .iter()
                    .any(|name| has_type(name.as_str().unwrap(), value)),
                _ => panic!("type {argument}"),
            },
            "const" => value == argument,
            "enum" => argument.as_array().unwrap().contains(value),
            "properties" => value.as_object().is_none_or(|members| {
                argument
                    .as_object()
                    .unwrap()
                    .iter()
                    .all(|(name, property)| {
                        members
                            .get(name)
                            .is_none_or(|member| matches(property, member))
                    })
            }),
            "required" => value.as_object().is_none_or(|members| {
                argument
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|name| members.contains_key(name.as_str().unwrap()))
            }),
            "additionalProperties" => {
                assert_eq!(argument, &json!(false));
                let known = keywords["properties"].as_object().unwrap();
                value
                    .as_object()
                    .is_none_or(|members| members.keys().all(|name| known.contains_key(name)))
            }
            "anyOf" => argument
                .as_array()
                .unwrap()
                .iter()
                .any(|choice| matches(choice, value)),
            "allOf" => argument
                .as_array()
                .unwrap()
                .iter()
                .all(|part| matches(part, value)),
            "items" => value
                .as_array()
                .is_none_or(|items| items.iter().all(|item| matches(argument, item))),
            "minItems" => value
                .as_array()
                .is_none_or(|items| items.len() as u64 >= argument.as_u64().unwrap()),
            "maxItems" => value
                .as_array()
                .is_none_or(|items| items.len() as u64 <= argument.as_u64().unwrap()),
            "uniqueItems" => value.as_array().is_none_or(|items| {
                items
                    .iter()
                    .enumerate()
                    .all(|(index, item)| !items[..index].contains(item))
            }),
            "minimum" => value
                .as_f64()
                .is_none_or(|number| number >= argument.as_f64().unwrap()),
            "maximum" => value
                .as_f64()
                .is_none_or(|number| number <= argument.as_f64().unwrap()),
            "maxLength" => value
                .as_str()
                .is_none_or(|text| text.chars().count() as u64 <= argument.as_u64().unwrap()),
            "pattern" => value
                .as_str()
                .is_none_or(|text| match argument.as_str().unwrap() {
                    "^[0-9a-f]{64}$" => {
                        text.len() == 64
                            && text
                                .bytes()
                                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    }
                    "^[^\\u0000]*$" => !text.contains('\0'),
                    other => panic!("pattern {other}"),
                }),
            other => panic!("the evaluator does not know {other}"),
        })
}

fn has_type(name: &str, value: &Value) -> bool {
    match name {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "string" => value.is_string(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        "number" => value.is_number(),
        // JSON Schema's integer: any number with no fraction.
        "integer" => value.as_f64().is_some_and(|number| number.fract() == 0.0),
        other => panic!("type {other}"),
    }
}

/// Whether the server takes `action` as an action (the engine may refuse
/// it afterwards); a step it published is undone, so the next action's
/// expected revision still holds.
fn server_takes(client: &mut Client<DurableRecovery>, action: &Value) -> bool {
    let line = call_line(1, "edit", &json!({ "action": action }));
    let replies = client.session(&[line]);
    let (line, reply) = replies.into_iter().next().unwrap();
    if reply.get("error").is_some() {
        // The parser's refusal: an integer past 2^53 - 1, NUL, too many
        // items.
        assert_eq!(reply["error"]["code"], -32700, "{line}");
        return false;
    }
    let called = checked_call("edit", line, reply);
    let structured = called.structured();
    if structured["ok"] == true {
        // An action that changes nothing (a move onto the object's own
        // tile) adds no step: applied is null and there is nothing to undo.
        if structured["applied"].is_null() {
            assert_eq!(structured["state"]["undo"], 0, "{action}");
            return true;
        }
        let undone = client.simple("undo");
        assert!(!undone.is_error(), "{action}\n{}", undone.line);
        assert_eq!(undone.ok()["applied"], Value::Null);
        return true;
    }
    let code = structured["code"].as_str().unwrap();
    !["action.invalid", "action.budget", "request.invalid"].contains(&code)
}

/// One action of each kind, in the decoder's order, every member at a
/// plausible value.
fn bases(revision: &str) -> Vec<Value> {
    let anchor = json!({"kind": "anchor", "plane": "main", "anchor": "a"});
    [
        json!({"kind": "move", "uid": "marker_1", "x": 4, "y": 2}),
        json!({"kind": "set_field", "uid": "marker_1", "field": "label", "value": {"a": [1, 2.5, null, true]}}),
        json!({"kind": "paint", "plane": "main", "layer": 0, "grid": "floor", "x": 0, "y": 0, "proto": "grass"}),
        json!({"kind": "paint_stroke", "plane": "main", "layer": 0, "grid": "floor", "cells": [[0, 0], [0, 1]], "proto": "grass"}),
        json!({"kind": "fill_terrain", "plane": "main", "layer": 0, "grid": "floor", "x": 0, "y": 0, "proto": "sand", "contiguous": true}),
        json!({"kind": "scatter_terrain", "plane": "main", "layer": 0, "grid": "floor", "cells": [[0, 0], [0, 1]], "palette": "speckle", "seed": 1234}),
        json!({"kind": "adjust_heights", "plane": "main", "layer": 0, "cells": [[0, 0], [0, 1]], "amount": 8}),
        json!({"kind": "flatten_heights", "plane": "main", "layer": 0, "cells": [[0, 0], [0, 1]], "target": -2}),
        json!({"kind": "smooth_heights", "plane": "main", "layer": 0, "cells": [[0, 0], [0, 1]], "kernel": 1}),
        json!({"kind": "ramp_heights", "plane": "main", "layer": 0, "from": [0, 0], "to": [5, 1], "radius": 1, "from_height": 0, "to_height": 4}),
        json!({"kind": "cliff_heights", "plane": "main", "layer": 0, "from": [0, 0], "to": [5, 1], "radius": 1, "drop": "right", "top": 4, "bottom": -2}),
        json!({"kind": "draw_road", "plane": "main", "layer": 0, "points": [[0, 0], [5, 1]], "heights": null, "style": "cobble", "radius": null, "seed": 7}),
        json!({"kind": "paint_zones", "plane": "main", "layer": 0, "cells": [[0, 0]], "zone": null}),
        json!({"kind": "remove", "uid": "marker_1"}),
        json!({"kind": "remove_objects", "plane": "main", "layer": 0, "cells": [[0, 0], [0, 1]], "protos": ["bush", "marker"]}),
        json!({"kind": "place", "plane": "main", "layer": 0, "x": 1, "y": 1, "proto": "marker"}),
        json!({"kind": "place_objects", "plane": "main", "layer": 0, "x": 1, "y": 1,
            "objects": [{"proto": "marker", "offset": [0, 0]}, {"proto": "stone", "offset": [1, 0]}]}),
        json!({"kind": "place_objects", "plane": "main", "layer": 0, "x": 1, "y": 1,
            "objects": [{"proto": "marker", "offset": [0, 0], "mix": "ruin"},
                {"proto": "marker", "offset": [1, 0], "variant": "old"}]}),
        json!({"kind": "scatter_objects", "plane": "main", "layer": 0, "cells": [[4, 0], [4, 1]],
            "entries": [{"proto": "marker", "weight": 2}, {"proto": "stone", "weight": 1}],
            "density": 900, "distance": 1, "ground": {"grid": "floor", "values": ["grass", "sand"]}, "seed": 7}),
        json!({"kind": "rename_zone", "plane": "main", "zone": "z", "name": null}),
        json!({"kind": "set_zone_parent", "plane": "main", "zone": "z", "parent": "y"}),
        json!({"kind": "create_zone", "plane": "main", "zone": "z", "name": "Z", "parent": null}),
        json!({"kind": "delete_zone", "plane": "main", "zone": "z"}),
        json!({"kind": "create_anchor", "plane": "main", "anchor": "a", "x": 1, "y": 1}),
        json!({"kind": "move_anchor", "plane": "main", "anchor": "a", "x": 2, "y": 1}),
        json!({"kind": "delete_anchor", "plane": "main", "anchor": "a"}),
        json!({"kind": "set_portal", "uid": "marker_1", "target": anchor}),
        json!({"kind": "reorder", "uid": "marker_1", "to": "up"}),
        json!({"kind": "set_sub_layer", "uid": "marker_1", "sub_layer": 3}),
        json!({"kind": "set_look", "uid": "marker_1"}),
    ]
    .into_iter()
    .map(|mut action| {
        action["expected"] = json!(revision);
        action
    })
    .collect()
}

fn anchor_target() -> Value {
    json!({"kind": "anchor", "plane": "main", "anchor": "a"})
}

/// Variations of `base` at and past the bounds of each of its members.
#[allow(clippy::too_many_lines)]
fn variations(base: &Value) -> Vec<Value> {
    const MOST: i64 = (1 << 53) - 1;
    let with = |name: &str, value: Value| {
        let mut action = base.clone();
        action[name] = value;
        action
    };
    let mut found = Vec::new();
    for (name, value) in base.as_object().unwrap() {
        let mut missing = base.clone();
        missing.as_object_mut().unwrap().remove(name);
        found.push(missing);
        match name.as_str() {
            "kind" => {
                found.push(with(name, json!("teleport")));
                found.push(with(name, json!("Move")));
            }
            "expected" => {
                found.push(with(name, json!("A".repeat(64))));
                found.push(with(name, json!(value.as_str().unwrap()[..63])));
            }
            "x" | "y" => {
                for number in [json!(MOST), json!(-MOST), json!(3.0), json!(1e3)] {
                    found.push(with(name, number));
                }
                found.push(with(name, json!(3.5)));
                found.push(with(name, json!("3")));
                found.push(with(name, json!(9.1e15)));
            }
            "layer" => {
                for number in [i64::from(i32::MAX), i64::from(i32::MIN)] {
                    found.push(with(name, json!(number)));
                    found.push(with(name, json!(number + number.signum())));
                }
                found.push(with(name, json!(0.0)));
            }
            "cells" => {
                let row = |count: i64| json!((0..count).map(|y| [0, y]).collect::<Vec<_>>());
                found.push(with(name, row(1)));
                found.push(with(name, row(4096)));
                found.push(with(name, row(4097)));
                found.push(with(name, json!([])));
                found.push(with(name, json!([[0, 0], [0, 0]])));
                found.push(with(name, json!([[0, 0, 1]])));
                found.push(with(name, json!([[0.0, 1.0]])));
                found.push(with(name, json!([[0, 0.5]])));
            }
            "target" => {
                // A flatten's height and a portal's place: each kind's
                // choice must refuse the other's form.
                for number in [0, 1024, -1024, 1025, -1025] {
                    found.push(with(name, json!(number)));
                }
                found.push(with(name, json!(-2.0)));
                found.push(with(name, json!(-0.0)));
                found.push(with(name, json!(7.5)));
                found.push(with(name, json!("7")));
                found.push(with(name, json!(anchor_target())));
                found.push(with(name, Value::Null));
                found.push(with(
                    name,
                    json!({"kind": "location", "plane": "main", "layer": 0, "at": [1.0, 2]}),
                ));
                found.push(with(
                    name,
                    json!({"kind": "location", "plane": "main", "layer": 0, "at": [1]}),
                ));
                found.push(with(name, json!({"kind": "anchor", "plane": "main"})));
                found.push(with(
                    name,
                    json!({"kind": "zone", "plane": "main", "anchor": "a"}),
                ));
            }
            "contiguous" => {
                found.push(with(name, json!(false)));
                found.push(with(name, Value::Null));
                found.push(with(name, json!(1)));
                found.push(with(name, json!(0)));
                found.push(with(name, json!("true")));
            }
            "seed" => {
                for number in [0, i64::from(u32::MAX)] {
                    found.push(with(name, json!(number)));
                }
                found.push(with(name, json!(i64::from(u32::MAX) + 1)));
                found.push(with(name, json!(-1)));
                found.push(with(name, json!(7.0)));
                found.push(with(name, json!(7.5)));
                found.push(with(name, json!("7")));
                found.push(with(name, Value::Null));
            }
            "amount" => {
                for number in [1, -1, 1024, -1024, 1025, -1025, 0] {
                    found.push(with(name, json!(number)));
                }
                found.push(with(name, json!(7.0)));
                found.push(with(name, json!(-0.0)));
                found.push(with(name, json!(7.5)));
                found.push(with(name, json!("7")));
                found.push(with(name, Value::Null));
            }
            "kernel" => {
                for number in [0, 1, 2, -1, 4_294_967_297_i64] {
                    found.push(with(name, json!(number)));
                }
                found.push(with(name, json!(1.0)));
                found.push(with(name, json!(1.5)));
                found.push(with(name, json!("1")));
                found.push(with(name, Value::Null));
            }
            "drop" => {
                for other in [
                    json!("left"),
                    json!("Left"),
                    json!("up"),
                    json!(1),
                    json!(true),
                ] {
                    found.push(with(name, other));
                }
                found.push(with(name, Value::Null));
            }
            // Each kept above or below the other, which the schema cannot
            // compare (see below).
            "top" => {
                for number in [4, 1024, 1025, -1025] {
                    found.push(with(name, json!(number)));
                }
                found.push(with(name, json!(3.0)));
                found.push(with(name, json!(7.5)));
                found.push(with(name, json!("7")));
                found.push(with(name, Value::Null));
            }
            "bottom" => {
                for number in [-1024, -1025, 1025] {
                    found.push(with(name, json!(number)));
                }
                found.push(with(name, json!(-2.0)));
                found.push(with(name, json!(-0.5)));
                found.push(with(name, json!("-2")));
                found.push(with(name, Value::Null));
            }
            "to" if value.is_string() => {
                for to in ["down", "top", "bottom", "Up", ""] {
                    found.push(with(name, json!(to)));
                }
                found.push(with(name, json!([1, 2])));
                found.push(with(name, json!(1)));
                found.push(with(name, Value::Null));
            }
            "from" | "to" => {
                // Integral floats; not a pair of integers. Points too far
                // apart or equal are the decoder's (see below).
                for pair in [json!([1.0, 2]), json!([3, 2.0])] {
                    found.push(with(name, pair));
                }
                for other in [
                    json!([1]),
                    json!([1, 2, 3]),
                    json!(["1", 2]),
                    json!([0.5, 1]),
                    json!({"x": 1, "y": 2}),
                    Value::Null,
                ] {
                    found.push(with(name, other));
                }
            }
            "sub_layer" => {
                for number in [0, 32_767, -32_768, 32_768, -32_769] {
                    found.push(with(name, json!(number)));
                }
                found.push(with(name, json!(-2.0)));
                found.push(with(name, json!(7.5)));
                found.push(with(name, json!("7")));
                found.push(with(name, Value::Null));
            }
            "radius" => {
                for number in [0, 8, 9, -1, 65_536] {
                    found.push(with(name, json!(number)));
                }
                found.push(with(name, json!(1.0)));
                found.push(with(name, json!(1.5)));
                found.push(with(name, json!("1")));
                found.push(with(name, Value::Null));
            }
            "points" => {
                // At and past the counts; integral floats; cells that are
                // not. A point twice in a row and points too far apart are
                // the decoder's (see below).
                let zigzag =
                    |count: i64| json!((0..count).map(|index| [0, index % 2]).collect::<Vec<_>>());
                found.push(with(name, zigzag(256)));
                found.push(with(name, zigzag(257)));
                found.push(with(name, json!([[0, 0]])));
                found.push(with(name, json!([])));
                found.push(with(name, json!([[0, 0], [1, 0], [0, 0]])));
                found.push(with(name, json!([[0.0, 0], [5, 1.0]])));
                found.push(with(name, json!([[0, 0.5], [5, 1]])));
                found.push(with(name, json!([[0, 0, 1], [5, 1]])));
                found.push(with(name, json!([[0], [5, 1]])));
                found.push(with(name, Value::Null));
            }
            "heights" => {
                // One per point at and past the bound, integral floats;
                // values that are not. A count other than the points' is
                // the decoder's (see below).
                for pair in [
                    json!([1024, -1024]),
                    json!([1025, 0]),
                    json!([0, -1025]),
                    json!([0.0, 4.0]),
                    json!([0.5, 4]),
                    json!(["0", 4]),
                    json!([null, 4]),
                ] {
                    found.push(with(name, pair));
                }
                found.push(with(name, Value::Null));
                found.push(with(name, json!(7)));
            }
            "from_height" | "to_height" => {
                for number in [0, 1024, -1024, 1025, -1025] {
                    found.push(with(name, json!(number)));
                }
                found.push(with(name, json!(-2.0)));
                found.push(with(name, json!(7.5)));
                found.push(with(name, json!("7")));
                found.push(with(name, Value::Null));
            }
            "value" => {
                found.push(with(name, Value::Null));
                found.push(with(name, json!("text")));
            }
            "objects" => {
                let member =
                    |proto: Value, offset: Value| json!({"proto": proto, "offset": offset});
                let marker = || json!("marker");
                // At and past the count; offsets at and past their bound,
                // integral floats, fractions; members that are not.
                found.push(with(name, json!([member(marker(), json!([0, 0]))])));
                found.push(with(name, json!(vec![member(marker(), json!([0, 0])); 64])));
                found.push(with(name, json!(vec![member(marker(), json!([0, 0])); 65])));
                found.push(with(name, json!([])));
                for offset in [
                    json!([4095, -4095]),
                    json!([4096, 0]),
                    json!([0, -4096]),
                    json!([1.0, 0]),
                    json!([0, 0.5]),
                    json!([0]),
                    json!([0, 0, 0]),
                    json!(["0", 0]),
                    json!(null),
                ] {
                    found.push(with(name, json!([member(marker(), offset)])));
                }
                found.push(with(
                    name,
                    json!([member(json!("u".repeat(4096)), json!([0, 0]))]),
                ));
                found.push(with(
                    name,
                    json!([member(json!("u".repeat(4097)), json!([0, 0]))]),
                ));
                found.push(with(name, json!([member(Value::Null, json!([0, 0]))])));
                found.push(with(name, json!([member(json!(7), json!([0, 0]))])));
                found.push(with(name, json!([{"proto": "marker"}])));
                found.push(with(name, json!([{"offset": [0, 0]}])));
                found.push(with(
                    name,
                    json!([{"proto": "marker", "offset": [0, 0], "layer": "item"}]),
                ));
                found.push(with(name, json!(["marker"])));
                found.push(with(name, json!({"proto": "marker", "offset": [0, 0]})));
                found.push(with(name, Value::Null));
            }
            "density" | "distance" => {
                for number in [0, 1, 16, 17, 1000, 1001, 65_536, -1] {
                    found.push(with(name, json!(number)));
                }
                found.push(with(name, json!(2.0)));
                found.push(with(name, json!(2.5)));
                found.push(with(name, json!("2")));
                found.push(with(name, Value::Null));
            }
            "entries" => {
                let stone = json!({"proto": "stone", "weight": 1});
                for count in [0, 32, 33] {
                    found.push(with(name, json!(vec![stone.clone(); count])));
                }
                for weight in [
                    json!(0),
                    json!(10_000),
                    json!(10_001),
                    json!(4_294_967_297_i64),
                    json!(2.0),
                    json!(1.5),
                    json!("1"),
                    Value::Null,
                ] {
                    found.push(with(name, json!([{"proto": "stone", "weight": weight}])));
                }
                for (member, value) in [
                    ("mix", json!("default")),
                    ("variant", json!("old")),
                    ("mix", Value::Null),
                    ("proto", json!("u".repeat(4097))),
                    ("layer", json!("item")),
                ] {
                    let mut entry = stone.clone();
                    entry[member] = value;
                    found.push(with(name, json!([entry])));
                }
                found.push(with(name, json!([{"proto": "stone"}])));
                found.push(with(name, json!([{"weight": 1}])));
                found.push(with(name, json!(["stone"])));
                found.push(with(name, stone));
                found.push(with(name, Value::Null));
            }
            "ground" => {
                let values = |count: usize| {
                    json!({"grid": "floor", "values": (0..count)
                        .map(|index| format!("v{index:03}"))
                        .collect::<Vec<_>>()})
                };
                for count in [0, 1, 256, 257] {
                    found.push(with(name, values(count)));
                }
                found.push(with(name, Value::Null));
                found.push(with(name, json!({"grid": "floor"})));
                found.push(with(name, json!({"values": ["grass"]})));
                found.push(with(
                    name,
                    json!({"grid": "floor", "values": ["grass", "grass"]}),
                ));
                found.push(with(name, json!({"grid": "floor", "values": [7]})));
                found.push(with(name, json!({"grid": "floor", "values": "grass"})));
                found.push(with(
                    name,
                    json!({"grid": "floor", "values": ["grass"], "layer": 0}),
                ));
                found.push(with(name, json!("grass")));
            }
            "protos" => {
                // Null, at and past the count, strings at and past their
                // bound, duplicates, members that are not strings. An
                // order that is not increasing is the decoder's (below).
                let names = |count: usize| {
                    json!(
                        (0..count)
                            .map(|index| format!("p{index:03}"))
                            .collect::<Vec<_>>()
                    )
                };
                found.push(with(name, Value::Null));
                found.push(with(name, names(1)));
                found.push(with(name, names(64)));
                found.push(with(name, names(65)));
                found.push(with(name, json!([])));
                found.push(with(name, json!(["bush", "bush"])));
                found.push(with(name, json!(["u".repeat(4096)])));
                found.push(with(name, json!(["u".repeat(4097)])));
                found.push(with(name, json!([7])));
                found.push(with(name, json!([null])));
                found.push(with(name, json!("marker")));
                found.push(with(name, json!({"proto": "marker"})));
            }
            _ => {
                // A string member: at its bound, past it, null, another type.
                found.push(with(name, json!("u".repeat(4096))));
                found.push(with(name, json!("u".repeat(4097))));
                found.push(with(name, Value::Null));
                found.push(with(name, json!(7)));
            }
        }
    }
    found.push(with("extra", json!(1)));
    // `walkable`: a boolean on a height edit only (true asks the engine,
    // which refuses it here without movement limits; false is the action
    // without it), on no other kind.
    for value in [
        json!(true),
        json!(false),
        Value::Null,
        json!(1),
        json!("true"),
    ] {
        found.push(with("walkable", value.clone()));
        // `check_walkable`: the same, on a ramp or a road only.
        found.push(with("check_walkable", value.clone()));
        // `by_terrain`: the same, on a stroke, a fill or a road only.
        found.push(with("by_terrain", value));
    }
    // `mix` and `variant`: a string on a placement or a look edit only.
    // Both at once is the decoder's (see below).
    for value in [json!("old"), Value::Null, json!(1), json!(["old"])] {
        found.push(with("mix", value.clone()));
        found.push(with("variant", value));
    }
    found.push(json!([base]));
    found
}

#[test]
fn the_action_schema_and_the_server_agree_at_every_bound() {
    let layout = Layout::new(|_| {});
    let mut client = layout.open(None);
    let replies = client.session(&[request(1, "tools/list", json!({}))]);
    let tools = replies[0].1["result"]["tools"].as_array().unwrap();
    let edit = tools.iter().find(|tool| tool["name"] == "edit").unwrap();
    let input = &edit["inputSchema"];
    let schema = &input["properties"]["action"];
    let revision = client.revision();
    let mut checked = 0;
    for base in bases(&revision) {
        let kind = base["kind"].as_str().unwrap().to_owned();
        assert!(matches(schema, &base), "{kind}");
        assert!(server_takes(&mut client, &base), "{kind}");
        for action in variations(&base) {
            let schema_takes = matches(schema, &action);
            assert_eq!(
                schema_takes,
                server_takes(&mut client, &action),
                "{kind}: {}",
                action.to_string().get(..400).unwrap_or(&action.to_string())
            );
            assert_eq!(matches(input, &json!({ "action": action })), schema_takes);
            checked += 1;
        }
    }
    assert!(checked > 300, "{checked}");
    assert!(!matches(input, &json!({})));
    assert!(!matches(
        input,
        &json!({"action": bases(&revision)[0], "x": 1})
    ));
}

/// What JSON Schema cannot say, each refused by the server: the decoder
/// stays the authority, and docs/MCP-EDITING.md names each of these.
#[test]
fn what_the_schema_cannot_express_the_server_still_refuses() {
    let layout = Layout::new(|_| {});
    let mut client = layout.open(None);
    let replies = client.session(&[request(1, "tools/list", json!({}))]);
    let tools = replies[0].1["result"]["tools"].as_array().unwrap();
    let schema = tools.iter().find(|tool| tool["name"] == "edit").unwrap()["inputSchema"]
        ["properties"]["action"]
        .clone();
    let revision = client.revision();
    let base = |action: Value| {
        let mut action = action;
        action["expected"] = json!(revision);
        action
    };
    let deep = (0..9).fold(json!(1), |value, _| json!([value]));
    for action in [
        // Cells out of order.
        base(
            json!({"kind": "paint_zones", "plane": "main", "layer": 0, "cells": [[0, 1], [0, 0]], "zone": null}),
        ),
        // A string of 4,096 characters but more bytes.
        base(json!({"kind": "remove", "uid": "\u{e9}".repeat(4096)})),
        // An object filter out of order.
        base(
            json!({"kind": "remove_objects", "plane": "main", "layer": 0, "cells": [[0, 0]], "protos": ["marker", "bush"]}),
        ),
        // A scatter's ground values out of order, and an entry that names
        // both a mix and a variant.
        base(
            json!({"kind": "scatter_objects", "plane": "main", "layer": 0, "cells": [[0, 0]],
            "entries": [{"proto": "stone", "weight": 1}], "density": 1, "distance": 1,
            "ground": {"grid": "floor", "values": ["sand", "grass"]}, "seed": 1}),
        ),
        base(
            json!({"kind": "scatter_objects", "plane": "main", "layer": 0, "cells": [[0, 0]],
            "entries": [{"proto": "marker", "weight": 1, "mix": "a", "variant": "b"}],
            "density": 1, "distance": 1, "ground": null, "seed": 1}),
        ),
        // A look that is both a mix and a variant, also in a stamp.
        base(
            json!({"kind": "place_objects", "plane": "main", "layer": 0, "x": 1, "y": 1,
            "objects": [{"proto": "marker", "offset": [0, 0], "mix": "a", "variant": "b"}]}),
        ),
        base(json!({"kind": "set_look", "uid": "marker_1", "mix": "a", "variant": "b"})),
        // A field value past the engine's budget.
        base(json!({"kind": "set_field", "uid": "marker_1", "field": "label", "value": deep})),
        // A ramp whose two points are one tile, or more than 4,096 apart.
        base(
            json!({"kind": "ramp_heights", "plane": "main", "layer": 0, "from": [2, 2], "to": [2, 2], "radius": 0, "from_height": 0, "to_height": 1}),
        ),
        base(
            json!({"kind": "ramp_heights", "plane": "main", "layer": 0, "from": [0, 0], "to": [0, 4097], "radius": 0, "from_height": 0, "to_height": 1}),
        ),
        // A cliff whose two points are one tile, or more than 4,096 apart,
        // or whose top is not above its bottom.
        base(
            json!({"kind": "cliff_heights", "plane": "main", "layer": 0, "from": [2, 2], "to": [2, 2], "radius": 1, "drop": "left", "top": 1, "bottom": 0}),
        ),
        base(
            json!({"kind": "cliff_heights", "plane": "main", "layer": 0, "from": [0, 0], "to": [4097, 0], "radius": 1, "drop": "left", "top": 1, "bottom": 0}),
        ),
        base(
            json!({"kind": "cliff_heights", "plane": "main", "layer": 0, "from": [0, 0], "to": [3, 0], "radius": 1, "drop": "left", "top": 2, "bottom": 2}),
        ),
        base(
            json!({"kind": "cliff_heights", "plane": "main", "layer": 0, "from": [0, 0], "to": [3, 0], "radius": 1, "drop": "right", "top": -5, "bottom": 2}),
        ),
        // A road with a point twice in a row, consecutive points more than
        // 4,096 apart, or heights not one per point.
        base(
            json!({"kind": "draw_road", "plane": "main", "layer": 0, "points": [[0, 0], [0, 0], [1, 0]], "heights": null, "style": "path", "radius": null, "seed": null}),
        ),
        base(
            json!({"kind": "draw_road", "plane": "main", "layer": 0, "points": [[0, 0], [4097, 0]], "heights": null, "style": "path", "radius": null, "seed": null}),
        ),
        base(
            json!({"kind": "draw_road", "plane": "main", "layer": 0, "points": [[0, 0], [3, 0]], "heights": [0], "style": "cobble", "radius": null, "seed": null}),
        ),
        // A road whose line covers more than 4,096 tiles over all segments.
        base(
            json!({"kind": "draw_road", "plane": "main", "layer": 0, "points": [[0, 0], [1366, 0], [0, 0], [1366, 0]], "heights": null, "style": "path", "radius": null, "seed": null}),
        ),
        // A stamp's prototype of 4,096 characters but more bytes.
        base(
            json!({"kind": "place_objects", "plane": "main", "layer": 0, "x": 1, "y": 1,
            "objects": [{"proto": "\u{e9}".repeat(4096), "offset": [0, 0]}]}),
        ),
    ] {
        assert!(matches(&schema, &action), "{action}");
        assert!(!server_takes(&mut client, &action), "{action}");
    }
}

/// An erase (decisions/0014-erase.md): the schema takes `proto: null` on
/// `paint`, `paint_stroke` and `fill_terrain` and on no other kind, still
/// requires the member, and the server agrees on each.
#[test]
fn the_schema_takes_a_null_proto_only_on_the_ground_kinds() {
    let layout = Layout::new(|_| {});
    let mut client = layout.open(None);
    let replies = client.session(&[request(1, "tools/list", json!({}))]);
    let tools = replies[0].1["result"]["tools"].as_array().unwrap();
    let edit = tools.iter().find(|tool| tool["name"] == "edit").unwrap();
    let schema = &edit["inputSchema"]["properties"]["action"];
    let revision = client.revision();
    for base in bases(&revision) {
        let kind = base["kind"].as_str().unwrap().to_owned();
        if base.get("proto").is_none() {
            continue;
        }
        let mut erase = base.clone();
        erase["proto"] = Value::Null;
        let ground = ["paint", "paint_stroke", "fill_terrain"].contains(&kind.as_str());
        assert_eq!(matches(schema, &erase), ground, "{kind}");
        assert_eq!(server_takes(&mut client, &erase), ground, "{kind}");
        let mut missing = base.clone();
        missing.as_object_mut().unwrap().remove("proto");
        assert!(!matches(schema, &missing), "{kind}");
    }
}

/// `by_terrain` (decisions/0016-by-terrain.md): an optional boolean on
/// `paint_stroke`, `fill_terrain` and `draw_road` only, never required;
/// the server takes `false` as the action without it.
#[test]
fn the_schema_offers_by_terrain_on_the_stroke_the_fill_and_the_road_only() {
    let layout = Layout::new(|_| {});
    let mut client = layout.open(None);
    let replies = client.session(&[request(1, "tools/list", json!({}))]);
    let tools = replies[0].1["result"]["tools"].as_array().unwrap();
    let edit = tools.iter().find(|tool| tool["name"] == "edit").unwrap();
    let schema = &edit["inputSchema"]["properties"]["action"];
    let choices = schema["anyOf"].as_array().unwrap();
    assert_eq!(choices.len(), 29);
    for choice in choices {
        let kind = choice["properties"]["kind"]["const"].as_str().unwrap();
        let offered = ["paint_stroke", "fill_terrain", "draw_road"].contains(&kind);
        let member = &choice["properties"]["by_terrain"];
        assert_eq!(!member.is_null(), offered, "{kind}");
        if offered {
            assert_eq!(member["type"], "boolean");
            assert_eq!(member["default"], false);
        }
        let required = choice["required"].as_array().unwrap();
        assert!(!required.contains(&json!("by_terrain")), "{kind}");
    }
    let revision = client.revision();
    for base in bases(&revision) {
        let kind = base["kind"].as_str().unwrap().to_owned();
        let offered = ["paint_stroke", "fill_terrain", "draw_road"].contains(&kind.as_str());
        for value in [json!(true), json!(false)] {
            let mut action = base.clone();
            action["by_terrain"] = value;
            assert_eq!(matches(schema, &action), offered, "{kind}");
            assert_eq!(server_takes(&mut client, &action), offered, "{kind}");
        }
    }
}
