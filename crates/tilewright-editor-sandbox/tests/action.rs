// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The typed JSON form of the edit Actions: exact round trips and strict,
//! fail-closed reading.

use serde_json::{Value, json};
use tilewright_editor_preview::{ObjectScatter, ScatterEntry, ScatterGround};
use tilewright_editor_sandbox::{decode_action, encode_action, limits};
use tilewright_editor_ui::cliff::Side;
use tilewright_editor_ui::stack_order::StackMove;
use tilewright_editor_ui::stamp::StampObject;
use tilewright_editor_ui::{Action, PortalTarget, RefusalCode, SelectionKey};
use tilewright_jsonc as jsonc;

fn read(text: &str) -> Result<Action, RefusalCode> {
    let document = jsonc::Document::parse(text, &jsonc::Limits::default()).unwrap();
    decode_action(document.root()).map_err(|error| error.code())
}

fn round_trip(action: &Action) {
    let text = encode_action(action).unwrap().to_string();
    assert_eq!(read(&text).as_ref(), Ok(action), "{text}");
    // One encoding: writing what was read gives the same bytes.
    assert_eq!(
        encode_action(&read(&text).unwrap()).unwrap().to_string(),
        text
    );
}

const MAX: i64 = limits::INTEGER;

#[test]
#[allow(clippy::too_many_lines)]
fn every_edit_kind_round_trips_exactly_with_edge_values() {
    let revision: [u8; 32] = std::array::from_fn(|index| u8::try_from(index * 7).unwrap());
    for kind in 0..KINDS {
        round_trip(&edit(kind, revision));
    }
    let odd = "quote \" backslash \\ newline \n bidi \u{202e} snow \u{2603}".to_owned();
    let long = "x".repeat(limits::TEXT_BYTES);
    let edges = vec![
        Action::Move {
            uid: odd.clone(),
            x: MAX,
            y: -MAX,
            expected: [0xff; 32],
        },
        Action::SetField {
            uid: String::new(),
            field: long.clone(),
            value: json!({"b": [1.5, -0.0, 1e300, null, true, MAX, -MAX], "a": {"deep": [[[[[["7"]]]]]]}}),
            expected: [0; 32],
        },
        Action::Paint {
            plane: odd.clone(),
            layer: i32::MIN,
            grid: "g".into(),
            x: 0,
            y: -1,
            proto: Some(long.clone()),
            expected: revision,
        },
        Action::PaintStroke {
            plane: "p".into(),
            layer: i32::MAX,
            grid: "g".into(),
            cells: (0..i64::try_from(limits::CELLS).unwrap())
                .map(|x| [x, -x])
                .collect(),
            proto: Some("t".into()),
            by_terrain: true,
            expected: revision,
        },
        Action::FillTerrain {
            plane: odd.clone(),
            layer: i32::MIN,
            grid: long.clone(),
            x: -MAX,
            y: MAX,
            proto: Some(String::new()),
            contiguous: false,
            by_terrain: false,
            expected: [0xff; 32],
        },
        Action::FillTerrain {
            plane: "p".into(),
            layer: i32::MAX,
            grid: "g".into(),
            x: 0,
            y: -0,
            proto: Some(long.clone()),
            contiguous: true,
            by_terrain: true,
            expected: [0; 32],
        },
        Action::ScatterTerrain {
            plane: odd.clone(),
            layer: i32::MIN,
            grid: long.clone(),
            cells: vec![[-MAX, MAX]],
            palette: long.clone(),
            seed: u32::MAX,
            expected: [0xff; 32],
        },
        Action::ScatterTerrain {
            plane: "p".into(),
            layer: i32::MAX,
            grid: "g".into(),
            cells: (0..i64::try_from(limits::CELLS).unwrap())
                .map(|x| [x, x])
                .collect(),
            palette: String::new(),
            seed: 0,
            expected: [0; 32],
        },
        Action::AdjustHeights {
            plane: odd.clone(),
            layer: i32::MIN,
            cells: vec![[-MAX, MAX]],
            amount: -limits::HEIGHT_AMOUNT,
            walkable: false,
            expected: [0xff; 32],
        },
        Action::AdjustHeights {
            plane: "p".into(),
            layer: i32::MAX,
            cells: (0..i64::try_from(limits::CELLS).unwrap())
                .map(|x| [x, x])
                .collect(),
            amount: limits::HEIGHT_AMOUNT,
            walkable: true,
            expected: [0; 32],
        },
        Action::FlattenHeights {
            plane: odd.clone(),
            layer: i32::MIN,
            cells: vec![[-MAX, MAX]],
            target: -limits::HEIGHT_TARGET,
            walkable: false,
            expected: [0xff; 32],
        },
        Action::FlattenHeights {
            plane: "p".into(),
            layer: i32::MAX,
            cells: (0..i64::try_from(limits::CELLS).unwrap())
                .map(|x| [x, x])
                .collect(),
            target: limits::HEIGHT_TARGET,
            walkable: true,
            expected: [0; 32],
        },
        Action::FlattenHeights {
            plane: "p".into(),
            layer: 0,
            cells: vec![[0, 0]],
            target: 0,
            walkable: false,
            expected: [0; 32],
        },
        Action::SmoothHeights {
            plane: odd.clone(),
            layer: i32::MIN,
            cells: vec![[-MAX, MAX]],
            kernel: limits::SMOOTH_KERNEL,
            walkable: false,
            expected: [0xff; 32],
        },
        Action::SmoothHeights {
            plane: "p".into(),
            layer: i32::MAX,
            cells: (0..i64::try_from(limits::CELLS).unwrap())
                .map(|x| [x, x])
                .collect(),
            kernel: 1,
            walkable: true,
            expected: [0; 32],
        },
        Action::RampHeights {
            plane: odd.clone(),
            layer: i32::MIN,
            from: [MAX, -MAX],
            to: [MAX - 4096, -MAX + 4096],
            radius: limits::RAMP_RADIUS,
            from_height: -limits::RAMP_HEIGHT,
            to_height: limits::RAMP_HEIGHT,
            check_walkable: true,
            expected: [0xff; 32],
        },
        Action::RampHeights {
            plane: "p".into(),
            layer: i32::MAX,
            from: [0, 0],
            to: [0, -1],
            radius: 0,
            from_height: 0,
            to_height: 0,
            check_walkable: false,
            expected: [0; 32],
        },
        Action::CliffHeights {
            plane: odd.clone(),
            layer: i32::MIN,
            from: [-MAX, MAX],
            to: [-MAX + 4096, MAX - 4096],
            radius: limits::RAMP_RADIUS,
            drop: Side::Left,
            top: limits::CLIFF_HEIGHT,
            bottom: -limits::CLIFF_HEIGHT,
            expected: [0xff; 32],
        },
        Action::CliffHeights {
            plane: "p".into(),
            layer: i32::MAX,
            from: [0, 0],
            to: [1, 0],
            radius: 1,
            drop: Side::Right,
            top: 1,
            bottom: 0,
            expected: [0; 32],
        },
        Action::DrawRoad {
            plane: odd.clone(),
            layer: i32::MIN,
            points: (0..256)
                .map(|index| [MAX - 16 * (index % 2), -MAX])
                .collect(),
            heights: Some(
                (0..256)
                    .map(|index| if index % 2 == 0 { 1024 } else { -1024 })
                    .collect(),
            ),
            style: odd.clone(),
            radius: Some(limits::RAMP_RADIUS),
            seed: Some(u32::MAX),
            check_walkable: true,
            by_terrain: true,
            expected: [0xff; 32],
        },
        Action::DrawRoad {
            plane: "p".into(),
            layer: 0,
            points: vec![[0, 0], [0, 1]],
            heights: None,
            style: "s".into(),
            radius: Some(0),
            seed: Some(0),
            check_walkable: false,
            by_terrain: true,
            expected: [0; 32],
        },
        Action::PaintZones {
            plane: "p".into(),
            layer: 0,
            cells: vec![[-1, 5], [0, -7], [0, -6]],
            zone: None,
            expected: revision,
        },
        Action::CreateZone {
            plane: "p".into(),
            zone: "z".into(),
            name: None,
            parent: Some(odd.clone()),
            expected: revision,
        },
        Action::RenameZone {
            plane: "p".into(),
            zone: "z".into(),
            name: None,
            expected: revision,
        },
        Action::SetZoneParent {
            plane: "p".into(),
            zone: "z".into(),
            parent: None,
            expected: revision,
        },
        Action::SetPortal {
            uid: "u".into(),
            target: None,
            expected: revision,
        },
        Action::RemoveObjects {
            plane: odd.clone(),
            layer: i32::MIN,
            cells: vec![[-MAX, -MAX], [MAX, MAX]],
            protos: None,
            skip_layers: None,
            expected: [0xff; 32],
        },
        Action::RemoveObjects {
            plane: "p".into(),
            layer: i32::MAX,
            cells: vec![[0, 0]],
            protos: Some(
                (0..limits::FILTER_PROTOS)
                    .map(|index| format!("{index:03}{}", "x".repeat(limits::TEXT_BYTES - 3)))
                    .collect(),
            ),
            skip_layers: None,
            expected: revision,
        },
        Action::SetPortal {
            uid: "u".into(),
            target: Some(PortalTarget::Location {
                plane: odd,
                layer: -3,
                at: [-MAX, MAX],
            }),
            expected: revision,
        },
    ];
    for action in &edges {
        round_trip(action);
    }
    for to in StackMove::ALL {
        round_trip(&Action::Reorder {
            uid: "u".into(),
            to,
            expected: revision,
        });
    }
    for sub_layer in [i16::MIN, 0, i16::MAX] {
        round_trip(&Action::SetSubLayer {
            uid: "u".into(),
            sub_layer,
            expected: revision,
        });
    }
}

#[test]
fn actions_that_are_not_edits_have_no_form() {
    let select = Action::Select {
        generation: 1,
        key: SelectionKey::Object { uid: "u".into() },
    };
    for action in [
        select,
        Action::ClearSelection,
        Action::Undo,
        Action::Redo,
        Action::Reopen,
    ] {
        let error = encode_action(&action).unwrap_err();
        assert_eq!(error.code(), RefusalCode::ActionInvalid, "{action:?}");
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn values_outside_the_bounds_are_refused_when_writing() {
    let revision = [1; 32];
    let moved = |x| Action::Move {
        uid: "u".into(),
        x,
        y: 0,
        expected: revision,
    };
    let field = |value: Value| Action::SetField {
        uid: "u".into(),
        field: "f".into(),
        value,
        expected: revision,
    };
    let stroke = |cells: usize| Action::PaintStroke {
        plane: "p".into(),
        layer: 0,
        grid: "g".into(),
        cells: (0..i64::try_from(cells).unwrap()).map(|x| [x, 0]).collect(),
        proto: Some("t".into()),
        by_terrain: false,
        expected: revision,
    };
    let filled = |x, y, proto: &str| Action::FillTerrain {
        plane: "p".into(),
        layer: 0,
        grid: "g".into(),
        x,
        y,
        proto: Some(proto.into()),
        contiguous: true,
        by_terrain: false,
        expected: revision,
    };
    let scattered = |cells: Vec<[i64; 2]>, palette: &str| Action::ScatterTerrain {
        plane: "p".into(),
        layer: 0,
        grid: "g".into(),
        cells,
        palette: palette.into(),
        seed: 7,
        expected: revision,
    };
    let raised = |amount: i32| Action::AdjustHeights {
        plane: "p".into(),
        layer: 0,
        cells: vec![[0, 0]],
        amount,
        walkable: false,
        expected: revision,
    };
    let flattened = |target: i32| Action::FlattenHeights {
        plane: "p".into(),
        layer: 0,
        cells: vec![[0, 0]],
        target,
        walkable: false,
        expected: revision,
    };
    let smoothed = |kernel: u32| Action::SmoothHeights {
        plane: "p".into(),
        layer: 0,
        cells: vec![[0, 0]],
        kernel,
        walkable: false,
        expected: revision,
    };
    let mut deep = json!(1);
    for _ in 0..=limits::FIELD_VALUE_DEPTH {
        deep = json!([deep]);
    }
    let cases = [
        (moved(MAX + 1), RefusalCode::ActionInvalid),
        (moved(i64::MIN), RefusalCode::ActionInvalid),
        (filled(MAX + 1, 0, "t"), RefusalCode::ActionInvalid),
        (filled(0, -MAX - 1, "t"), RefusalCode::ActionInvalid),
        (filled(0, 0, "nul \u{0}"), RefusalCode::ActionInvalid),
        (
            filled(0, 0, &"t".repeat(limits::TEXT_BYTES + 1)),
            RefusalCode::ActionBudget,
        ),
        (
            scattered(vec![[MAX + 1, 0]], "s"),
            RefusalCode::ActionInvalid,
        ),
        (scattered(vec![], "s"), RefusalCode::ActionInvalid),
        (
            scattered(vec![[1, 0], [0, 0]], "s"),
            RefusalCode::ActionInvalid,
        ),
        (
            scattered(vec![[0, 0]], "nul \u{0}"),
            RefusalCode::ActionInvalid,
        ),
        (
            scattered(vec![[0, 0]], &"s".repeat(limits::TEXT_BYTES + 1)),
            RefusalCode::ActionBudget,
        ),
        (
            scattered(
                (0..=i64::try_from(limits::CELLS).unwrap())
                    .map(|x| [x, 0])
                    .collect(),
                "s",
            ),
            RefusalCode::ActionBudget,
        ),
        (raised(0), RefusalCode::ActionInvalid),
        (raised(1025), RefusalCode::ActionInvalid),
        (raised(-1025), RefusalCode::ActionInvalid),
        (raised(i32::MIN), RefusalCode::ActionInvalid),
        (flattened(1025), RefusalCode::ActionInvalid),
        (flattened(-1025), RefusalCode::ActionInvalid),
        (flattened(i32::MAX), RefusalCode::ActionInvalid),
        (flattened(i32::MIN), RefusalCode::ActionInvalid),
        (smoothed(0), RefusalCode::ActionInvalid),
        (smoothed(2), RefusalCode::ActionInvalid),
        (smoothed(u32::MAX), RefusalCode::ActionInvalid),
        (field(json!(u64::MAX)), RefusalCode::ActionInvalid),
        (
            field(json!({"a": ["nul \u{0}"]})),
            RefusalCode::ActionInvalid,
        ),
        (field(json!({"nul \u{0}": 1})), RefusalCode::ActionInvalid),
        (
            field(json!(vec![0; limits::FIELD_VALUE_ENTRIES])),
            RefusalCode::ActionBudget,
        ),
        (
            field(Value::Object(
                (0..=limits::OBJECT_KEYS)
                    .map(|key| (key.to_string(), json!(0)))
                    .collect(),
            )),
            RefusalCode::ActionBudget,
        ),
        (stroke(0), RefusalCode::ActionInvalid),
        (
            Action::PaintZones {
                plane: "p".into(),
                layer: 0,
                cells: vec![[1, 0], [0, 0]],
                zone: None,
                expected: revision,
            },
            RefusalCode::ActionInvalid,
        ),
        (
            Action::PaintZones {
                plane: "p".into(),
                layer: 0,
                cells: vec![[1, 0], [1, 0]],
                zone: None,
                expected: revision,
            },
            RefusalCode::ActionInvalid,
        ),
        (
            Action::Remove {
                uid: "nul \u{0}".into(),
                expected: revision,
            },
            RefusalCode::ActionInvalid,
        ),
        (field(json!([MAX + 1])), RefusalCode::ActionInvalid),
        (field(deep), RefusalCode::ActionBudget),
        (
            field(json!("x".repeat(limits::FIELD_VALUE_BYTES))),
            RefusalCode::ActionBudget,
        ),
        (stroke(limits::CELLS + 1), RefusalCode::ActionBudget),
        (
            Action::Remove {
                uid: "x".repeat(limits::TEXT_BYTES + 1),
                expected: revision,
            },
            RefusalCode::ActionBudget,
        ),
        (
            Action::RenameZone {
                plane: "p".into(),
                zone: "z".into(),
                name: Some("x".repeat(limits::TEXT_BYTES + 1)),
                expected: revision,
            },
            RefusalCode::ActionBudget,
        ),
    ];
    for (action, code) in cases {
        let text = format!("{action:?}");
        let error = encode_action(&action).unwrap_err();
        assert_eq!(error.code(), code, "{}", &text[..text.len().min(80)]);
    }
    // The bounds themselves are allowed.
    round_trip(&stroke(limits::CELLS));
    let mut deepest = json!(1);
    for _ in 0..limits::FIELD_VALUE_DEPTH {
        deepest = json!([deepest]);
    }
    round_trip(&field(deepest));
    // The value and its 4,095 entries are the engine's 4,096.
    round_trip(&field(json!(vec![0; limits::FIELD_VALUE_ENTRIES - 1])));
    round_trip(&field(Value::Object(
        (0..limits::OBJECT_KEYS)
            .map(|key| (key.to_string(), json!(0)))
            .collect(),
    )));
}

/// The writer's exact bytes, so that a change of the JSON library's
/// number or string formatting, or of its member order, is noticed.
#[test]
fn the_writer_emits_these_exact_bytes() {
    let action = Action::SetField {
        uid: "u".into(),
        field: "f".into(),
        value: json!({
            "z": [1e16, 1e-7, -0.0, 0.5, 1.797_693_134_862_315_7e308, -3, 0],
            "a": "ctl \u{1} tab \t nl \n del \u{7f} ls \u{2028} bmp \u{e9} astral \u{1f600} quote \" slash \\ /",
            "M": null,
            "b": true,
        }),
        expected: [0xa5; 32],
    };
    let text = encode_action(&action).unwrap().to_string();
    // Members sorted, no whitespace; only quote, backslash and control
    // characters below U+0020 escaped (DEL, U+2028 and non-ASCII raw);
    // shortest round-trip floats with a signed exponent.
    let golden = concat!(
        "{\"expected\":\"a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5\",",
        "\"field\":\"f\",\"kind\":\"set_field\",\"uid\":\"u\",\"value\":{\"M\":null,",
        "\"a\":\"ctl \\u0001 tab \\t nl \\n del \u{7f} ls \u{2028} bmp \u{e9} astral \u{1f600}",
        " quote \\\" slash \\\\ /\",\"b\":true,",
        "\"z\":[1e+16,1e-7,-0.0,0.5,1.7976931348623157e+308,-3,0]}}",
    );
    assert_eq!(text, golden);
    assert_eq!(read(&text), Ok(action));
}

#[test]
#[allow(clippy::too_many_lines)]
fn reading_refuses_every_other_form() {
    let good = encode_action(&edit(14, [3; 32])).unwrap();
    assert!(read(&good.to_string()).is_ok());
    let paint = encode_action(&edit(3, [3; 32])).unwrap();
    let place = encode_action(&edit(6, [3; 32])).unwrap();
    let field = encode_action(&edit(1, [3; 32])).unwrap();
    let fill = encode_action(&edit(15, [3; 32])).unwrap();
    let scatter = encode_action(&edit(17, [3; 32])).unwrap();
    assert_eq!(scatter["kind"], "scatter_terrain");
    let heights = encode_action(&edit(18, [3; 32])).unwrap();
    assert_eq!(heights["kind"], "adjust_heights");
    let flatten = encode_action(&edit(21, [3; 32])).unwrap();
    assert_eq!(flatten["kind"], "flatten_heights");
    let smooth = encode_action(&edit(19, [3; 32])).unwrap();
    assert_eq!(smooth["kind"], "smooth_heights");
    let ramp = encode_action(&edit(22, [3; 32])).unwrap();
    assert_eq!(ramp["kind"], "ramp_heights");
    let cliff = encode_action(&edit(23, [3; 32])).unwrap();
    assert_eq!(cliff["kind"], "cliff_heights");
    assert_eq!(smooth["kernel"], 1);
    let reorder = encode_action(&edit(26, [3; 32])).unwrap();
    assert_eq!(reorder["to"], "bottom");
    let sub_layer = encode_action(&edit(27, [3; 32])).unwrap();
    assert_eq!(sub_layer["sub_layer"], -3);
    let with = |base: &Value, key: &str, value: Value| {
        let mut changed = base.clone();
        changed[key] = value;
        changed.to_string()
    };
    let with_value = |base: &Value, key: &str, value: Value| {
        let mut changed = base.clone();
        changed[key] = value;
        changed
    };
    let without = |base: &Value, key: &str| {
        let mut changed = base.clone();
        changed.as_object_mut().unwrap().remove(key);
        changed.to_string()
    };
    let invalid = [
        with(&good, "kind", json!("select")),
        with(&good, "kind", json!("Set_Portal")),
        with(&good, "kind", json!(1)),
        without(&good, "kind"),
        with(&good, "extra", json!(null)),
        without(&good, "target"),
        without(&good, "expected"),
        with(&good, "expected", json!("AB".repeat(32))),
        with(&good, "expected", json!("ab".repeat(31))),
        with(&good, "expected", json!(null)),
        with(&good, "uid", json!(1)),
        with(&good, "uid", json!(null)),
        with(&good, "target", json!({"kind": "anchor", "plane": "p"})),
        with(
            &good,
            "target",
            json!({"kind": "anchor", "plane": "p", "anchor": "a", "x": 1}),
        ),
        with(
            &good,
            "target",
            json!({"kind": "tile", "plane": "p", "anchor": "a"}),
        ),
        with(
            &good,
            "target",
            json!({"kind": "location", "plane": "p", "layer": 0, "at": [1]}),
        ),
        with(&good, "target", json!("anchor")),
        with(&paint, "layer", json!(i64::from(i32::MAX) + 1)),
        with(&paint, "layer", json!(1.0)),
        with(&paint, "layer", json!("0")),
        with(&paint, "cells", json!([[1, 2, 3]])),
        with(&paint, "cells", json!([[1]])),
        with(&paint, "cells", json!([["1", 2]])),
        with(&paint, "cells", json!([[1.5, 2]])),
        with(&paint, "cells", json!({"0": [1, 2]})),
        with(&paint, "cells", json!([])),
        with(&paint, "cells", json!([[1, 1], [0, 0]])),
        with(&paint, "cells", json!([[0, 0], [0, 0]])),
        with(&paint, "cells", json!([[0, 1], [0, 0]])),
        with(&place, "x", json!(2.0)),
        with(&reorder, "to", json!("Up")),
        with(&reorder, "to", json!("front")),
        with(&reorder, "to", json!(0)),
        with(&reorder, "to", json!(null)),
        with(&reorder, "index", json!(0)),
        without(&reorder, "to"),
        with(&sub_layer, "sub_layer", json!(32_768)),
        with(&sub_layer, "sub_layer", json!(-32_769)),
        with(&sub_layer, "sub_layer", json!(1.0)),
        with(&sub_layer, "sub_layer", json!("1")),
        with(&sub_layer, "sub_layer", json!(null)),
        with(&sub_layer, "layer", json!("item")),
        without(&sub_layer, "sub_layer"),
        with(&place, "x", json!(null)),
        without(&field, "value"),
        with(&fill, "contiguous", json!(null)),
        with(&fill, "contiguous", json!(1)),
        with(&fill, "contiguous", json!(0)),
        with(&fill, "contiguous", json!("true")),
        with(&fill, "contiguous", json!([true])),
        without(&fill, "contiguous"),
        without(&fill, "grid"),
        with(&fill, "cells", json!([[0, 0]])),
        with(&fill, "x", json!(1.5)),
        with(&fill, "y", json!("0")),
        with(&fill, "kind", json!("fill")),
        with(&scatter, "seed", json!(-1)),
        with(&scatter, "seed", json!(4_294_967_296_i64)),
        with(&scatter, "seed", json!(1.5)),
        with(&scatter, "seed", json!("1234")),
        with(&scatter, "seed", json!(null)),
        without(&scatter, "seed"),
        without(&scatter, "palette"),
        with(&scatter, "palette", json!(null)),
        with(&scatter, "palette", json!(["speckle"])),
        with(&scatter, "palette", json!({"grass": 3})),
        with(&scatter, "cells", json!([])),
        with(&scatter, "cells", json!([[1, 0], [0, 0]])),
        with(&scatter, "proto", json!("grass")),
        with(&scatter, "kind", json!("scatter")),
        with(&heights, "amount", json!(0)),
        with(&heights, "amount", json!(1025)),
        with(&heights, "amount", json!(-1025)),
        with(&heights, "amount", json!(4_294_967_301_i64)),
        with(&heights, "amount", json!(5.0)),
        with(&heights, "amount", json!(-0.0)),
        with(&heights, "amount", json!("5")),
        with(&heights, "amount", json!(null)),
        without(&heights, "amount"),
        with(&heights, "grid", json!("height")),
        with(&heights, "cells", json!([])),
        with(&heights, "cells", json!([[0, 0], [0, 0]])),
        with(&heights, "kind", json!("raise_terrain")),
        with(&flatten, "target", json!(1025)),
        with(&flatten, "target", json!(-1025)),
        with(&flatten, "target", json!(4_294_967_296_i64)),
        with(&flatten, "target", json!(-2.0)),
        with(&flatten, "target", json!("-2")),
        with(&flatten, "target", json!(null)),
        with(
            &flatten,
            "target",
            json!({"kind": "anchor", "plane": "main", "anchor": "a"}),
        ),
        without(&flatten, "target"),
        with(&flatten, "amount", json!(1)),
        with(&flatten, "grid", json!("height")),
        with(&flatten, "cells", json!([])),
        with(&flatten, "cells", json!([[1, 0], [0, 0]])),
        with(&flatten, "kind", json!("flatten")),
        with(&smooth, "kernel", json!(2)),
        with(&smooth, "kernel", json!(0)),
        with(&smooth, "kernel", json!(-1)),
        with(&smooth, "kernel", json!(4_294_967_297_i64)),
        with(&smooth, "kernel", json!(1.0)),
        with(&smooth, "kernel", json!("1")),
        with(&smooth, "kernel", json!(null)),
        without(&smooth, "kernel"),
        with(&smooth, "amount", json!(1)),
        with(&smooth, "target", json!(1)),
        with(&smooth, "grid", json!("height")),
        with(&smooth, "cells", json!([])),
        with(&smooth, "cells", json!([[1, 0], [0, 0]])),
        with(&smooth, "kind", json!("smooth")),
        with(&ramp, "from", json!([0, 2, 1])),
        with(&ramp, "from", json!([0])),
        with(&ramp, "from", json!([0.0, 2])),
        with(&ramp, "from", json!([0, 2.5])),
        with(&ramp, "from", json!({"x": 0, "y": 2})),
        with(&ramp, "from", json!(null)),
        with(&ramp, "to", json!([0, 2])),
        with(&ramp, "to", json!([4097, 2])),
        with(&ramp, "to", json!([0, -4095])),
        without(&ramp, "to"),
        with(&ramp, "radius", json!(9)),
        with(&ramp, "radius", json!(-1)),
        with(&ramp, "radius", json!(65_536)),
        with(&ramp, "radius", json!(1.0)),
        with(&ramp, "radius", json!("1")),
        with(&ramp, "radius", json!(null)),
        without(&ramp, "radius"),
        with(&ramp, "from_height", json!(1025)),
        with(&ramp, "from_height", json!(-1025)),
        with(&ramp, "to_height", json!(4_294_967_302_i64)),
        with(&ramp, "to_height", json!(6.0)),
        with(&ramp, "to_height", json!("6")),
        with(&ramp, "to_height", json!(null)),
        without(&ramp, "from_height"),
        with(&ramp, "cells", json!([[0, 0]])),
        with(&ramp, "grid", json!("height")),
        with(&ramp, "kind", json!("ramp")),
        // `check_walkable` is written only as true, and only on a ramp;
        // a ramp has no `walkable`.
        with(&ramp, "check_walkable", json!(false)),
        with(&ramp, "check_walkable", json!(null)),
        with(&ramp, "check_walkable", json!(1)),
        with(&ramp, "check_walkable", json!("true")),
        with(&ramp, "walkable", json!(true)),
        with(&heights, "check_walkable", json!(true)),
        with(&flatten, "check_walkable", json!(true)),
        with(&good, "check_walkable", json!(true)),
        without(&with_value(&ramp, "check_walkable", json!(true)), "radius"),
        // A cliff: its members, its points, the order of its heights, and
        // neither `walkable` nor `check_walkable` (decisions/0017-cliff.md).
        with(&cliff, "from", json!([0, 2, 1])),
        with(&cliff, "from", json!([0.5, 2])),
        with(&cliff, "from", json!(null)),
        with(&cliff, "to", json!(cliff["from"].clone())),
        with(&cliff, "to", json!([4097, 4])),
        without(&cliff, "to"),
        with(&cliff, "radius", json!(9)),
        with(&cliff, "radius", json!(0)),
        with(&cliff, "radius", json!(-1)),
        with(&cliff, "radius", json!(1.0)),
        with(&cliff, "radius", json!(null)),
        with(&cliff, "drop", json!("Left")),
        with(&cliff, "drop", json!("up")),
        with(&cliff, "drop", json!(1)),
        with(&cliff, "drop", json!(null)),
        with(&cliff, "drop", json!(true)),
        without(&cliff, "drop"),
        with(&cliff, "top", json!(1025)),
        with(&cliff, "top", json!(-4)),
        with(&cliff, "top", json!(cliff["bottom"].clone())),
        with(&cliff, "top", json!(6.0)),
        with(&cliff, "top", json!("6")),
        with(&cliff, "bottom", json!(-1025)),
        with(&cliff, "bottom", json!(null)),
        without(&cliff, "bottom"),
        with(&cliff, "from_height", json!(0)),
        with(&cliff, "cells", json!([[0, 0]])),
        with(&cliff, "kind", json!("cliff")),
        with(&cliff, "walkable", json!(true)),
        with(&cliff, "walkable", json!(false)),
        with(&cliff, "check_walkable", json!(true)),
        with(&cliff, "check_walkable", json!(false)),
        with(&cliff, "by_terrain", json!(true)),
        with(&ramp, "drop", json!("left")),
        // `walkable` is written only as true, and only on a height edit.
        with(&heights, "walkable", json!(false)),
        with(&flatten, "walkable", json!(false)),
        with(&smooth, "walkable", json!(false)),
        with(&heights, "walkable", json!(null)),
        with(&heights, "walkable", json!(1)),
        with(&heights, "walkable", json!("true")),
        with(&paint, "walkable", json!(true)),
        with(&scatter, "walkable", json!(true)),
        with(&good, "walkable", json!(true)),
        without(&with_value(&heights, "walkable", json!(true)), "amount"),
        // `by_terrain` is written only as true, and only on a stroke or a
        // fill (decisions/0016-by-terrain.md).
        with(&paint, "by_terrain", json!(false)),
        with(&fill, "by_terrain", json!(false)),
        with(&paint, "by_terrain", json!(null)),
        with(&fill, "by_terrain", json!(1)),
        with(&paint, "by_terrain", json!("true")),
        with(&scatter, "by_terrain", json!(true)),
        with(&heights, "by_terrain", json!(true)),
        with(&ramp, "by_terrain", json!(true)),
        with(&good, "by_terrain", json!(true)),
        with(
            &with_value(&heights, "walkable", json!(true)),
            "by_terrain",
            json!(true),
        ),
        with(&paint, "walkable", json!(true)),
        with(&fill, "check_walkable", json!(true)),
        without(&with_value(&fill, "by_terrain", json!(true)), "contiguous"),
        "[]".into(),
        "\"move\"".into(),
    ];
    for text in &invalid {
        assert_eq!(read(text), Err(RefusalCode::ActionInvalid), "{text}");
    }
    let mut deep = json!(1);
    for _ in 0..=limits::FIELD_VALUE_DEPTH {
        deep = json!([deep]);
    }
    let over = [
        with(&field, "value", deep),
        with(&good, "uid", json!("x".repeat(limits::TEXT_BYTES + 1))),
        with(&paint, "cells", json!(vec![[0, 0]; limits::CELLS + 1])),
        with(&fill, "proto", json!("x".repeat(limits::TEXT_BYTES + 1))),
        with(
            &scatter,
            "palette",
            json!("x".repeat(limits::TEXT_BYTES + 1)),
        ),
        with(&scatter, "cells", json!(vec![[0, 0]; limits::CELLS + 1])),
    ];
    for text in &over {
        assert_eq!(
            read(text),
            Err(RefusalCode::ActionBudget),
            "{}",
            &text[..80]
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_stamp_round_trips_at_its_bounds_and_refuses_every_other_form() {
    use tilewright_editor_ui::stamp::StampObject;
    use tilewright_source::VariantChoice;
    let member = |proto: &str, offset: [i64; 2]| StampObject {
        proto: proto.into(),
        offset,
        look: None,
    };
    let stamped = |x: i64, objects: Vec<StampObject>| Action::PlaceObjects {
        plane: "main".into(),
        layer: -3,
        x,
        y: -MAX,
        objects,
        expected: [0x5c; 32],
    };
    let edge = limits::STAMP_OFFSET;
    // One member; the most members, each at an extreme offset; repeated
    // members; odd and longest prototype strings; the World's extremes.
    round_trip(&stamped(0, vec![member("marker", [0, 0])]));
    round_trip(&stamped(
        MAX,
        (0..limits::STAMP_OBJECTS)
            .map(|index| {
                let sign = if index % 2 == 0 { 1 } else { -1 };
                member(&format!("p{index}"), [sign * edge, -sign * edge])
            })
            .collect(),
    ));
    round_trip(&stamped(
        -MAX,
        vec![
            member("quote \" backslash \\ bidi \u{202e}", [1, 1]),
            member(&"x".repeat(limits::TEXT_BYTES), [1, 1]),
            member("quote \" backslash \\ bidi \u{202e}", [1, 1]),
        ],
    ));
    // Looks, each on its own member (ADR 0025); without one, none is written.
    let looked = |look| StampObject {
        look: Some(look),
        ..member("marker", [0, 0])
    };
    let looks = stamped(
        0,
        vec![
            looked(VariantChoice::Mix("ruin".into())),
            looked(VariantChoice::Variant("old".into())),
            member("marker", [0, 0]),
        ],
    );
    round_trip(&looks);
    assert_eq!(
        encode_action(&looks).unwrap()["objects"],
        json!([
            {"proto": "marker", "offset": [0, 0], "mix": "ruin"},
            {"proto": "marker", "offset": [0, 0], "variant": "old"},
            {"proto": "marker", "offset": [0, 0]},
        ])
    );
    // The writer refuses what the engine would never record.
    for (action, code) in [
        (stamped(0, Vec::new()), RefusalCode::ActionInvalid),
        (
            stamped(0, vec![member("m", [0, 0]); limits::STAMP_OBJECTS + 1]),
            RefusalCode::ActionBudget,
        ),
        (
            stamped(0, vec![member("m", [edge + 1, 0])]),
            RefusalCode::ActionInvalid,
        ),
        (
            stamped(0, vec![member("m", [0, i64::MIN])]),
            RefusalCode::ActionInvalid,
        ),
        (
            stamped(MAX + 1, vec![member("m", [0, 0])]),
            RefusalCode::ActionInvalid,
        ),
        (
            stamped(0, vec![member("nul \u{0}", [0, 0])]),
            RefusalCode::ActionInvalid,
        ),
        (
            stamped(0, vec![member(&"x".repeat(limits::TEXT_BYTES + 1), [0, 0])]),
            RefusalCode::ActionBudget,
        ),
    ] {
        let text = format!("{action:?}");
        assert_eq!(
            encode_action(&action).unwrap_err().code(),
            code,
            "{}",
            &text[..text.len().min(120)]
        );
    }
    // The reader takes exactly the writer's form.
    let good = encode_action(&edit(20, [3; 32])).unwrap();
    assert_eq!(good["kind"], "place_objects");
    assert!(read(&good.to_string()).is_ok());
    let with = |key: &str, value: Value| {
        let mut changed = good.clone();
        changed[key] = value;
        changed.to_string()
    };
    let without = |key: &str| {
        let mut changed = good.clone();
        changed.as_object_mut().unwrap().remove(key);
        changed.to_string()
    };
    let invalid = [
        with("objects", json!([])),
        with("objects", json!(null)),
        with("objects", json!({"proto": "marker", "offset": [0, 0]})),
        with("objects", json!([{"proto": "marker"}])),
        with("objects", json!([{"offset": [0, 0]}])),
        with(
            "objects",
            json!([{"proto": "marker", "offset": [0, 0], "layer": "item"}]),
        ),
        with(
            "objects",
            json!([{"proto": "marker", "offset": [0, 0], "uid": "o.a"}]),
        ),
        with("objects", json!([{"proto": "marker", "offset": [0]}])),
        with("objects", json!([{"proto": "marker", "offset": [0, 0, 0]}])),
        with("objects", json!([{"proto": "marker", "offset": [0.0, 0]}])),
        with("objects", json!([{"proto": "marker", "offset": ["0", 0]}])),
        with(
            "objects",
            json!([{"proto": "marker", "offset": {"dx": 0, "dy": 0}}]),
        ),
        with(
            "objects",
            json!([{"proto": "marker", "offset": [edge + 1, 0]}]),
        ),
        with(
            "objects",
            json!([{"proto": "marker", "offset": [0, -edge - 1]}]),
        ),
        with("objects", json!([{"proto": 1, "offset": [0, 0]}])),
        with(
            "objects",
            json!([{"proto": "marker", "offset": [0, 0], "mix": "a", "variant": "b"}]),
        ),
        with(
            "objects",
            json!([{"proto": "marker", "offset": [0, 0], "mix": null}]),
        ),
        with("objects", json!([{"proto": null, "offset": [0, 0]}])),
        with("objects", json!(["marker"])),
        with("objects", json!([[0, 0]])),
        without("objects"),
        without("x"),
        with("x", json!(5.0)),
        with("proto", json!("marker")),
        with("cells", json!([[0, 0]])),
        with("kind", json!("place_stamp")),
        with("kind", json!("place")),
    ];
    for text in &invalid {
        assert_eq!(read(text), Err(RefusalCode::ActionInvalid), "{text}");
    }
    let over = [
        with(
            "objects",
            json!(vec![
                json!({"proto": "m", "offset": [0, 0]});
                limits::STAMP_OBJECTS + 1
            ]),
        ),
        with(
            "objects",
            json!([{"proto": "x".repeat(limits::TEXT_BYTES + 1), "offset": [0, 0]}]),
        ),
    ];
    for text in &over {
        assert_eq!(
            read(text),
            Err(RefusalCode::ActionBudget),
            "{}",
            &text[..80]
        );
    }
    // A place with an objects member, or a stamp read as a place, is not a
    // form either.
    let place = encode_action(&edit(6, [3; 32])).unwrap();
    let mut both = place.clone();
    both["objects"] = good["objects"].clone();
    assert_eq!(read(&both.to_string()), Err(RefusalCode::ActionInvalid));
}

#[test]
fn walkable_is_written_only_when_true_and_old_steps_read_as_before() {
    let revision = [7; 32];
    for kind in [18, 21, 19] {
        let plain = edit(kind, revision);
        // The form recorded before `walkable` existed: no such member.
        let text = encode_action(&plain).unwrap().to_string();
        assert!(!text.contains("walkable"), "{text}");
        let read_back = read(&text).unwrap();
        assert_eq!(read_back, plain);
        // Kept walkable: the same form with "walkable": true, which reads
        // back as itself.
        let walkable = match plain {
            Action::AdjustHeights {
                plane,
                layer,
                cells,
                amount,
                expected,
                ..
            } => Action::AdjustHeights {
                plane,
                layer,
                cells,
                amount,
                walkable: true,
                expected,
            },
            Action::FlattenHeights {
                plane,
                layer,
                cells,
                target,
                expected,
                ..
            } => Action::FlattenHeights {
                plane,
                layer,
                cells,
                target,
                walkable: true,
                expected,
            },
            Action::SmoothHeights {
                plane,
                layer,
                cells,
                kernel,
                expected,
                ..
            } => Action::SmoothHeights {
                plane,
                layer,
                cells,
                kernel,
                walkable: true,
                expected,
            },
            other => panic!("not a height edit: {other:?}"),
        };
        let encoded = encode_action(&walkable).unwrap();
        assert_eq!(encoded["walkable"], json!(true));
        let mut without: Value = encoded.clone();
        without.as_object_mut().unwrap().remove("walkable");
        assert_eq!(without.to_string(), text);
        round_trip(&walkable);
    }
}

/// `by_terrain` (decisions/0016-by-terrain.md) is written only as `true`,
/// on a stroke or a fill, erase included: the form without it is the form
/// before the member existed, byte for byte.
#[test]
fn by_terrain_is_written_only_when_true() {
    for kind in [3, 15, 16] {
        let plain = edit(kind, [7; 32]);
        let text = encode_action(&plain).unwrap().to_string();
        assert!(!text.contains("by_terrain"), "{text}");
        assert_eq!(read(&text).unwrap(), plain);
        for proto in [Some("grass".to_owned()), None] {
            let matched = match plain.clone() {
                Action::PaintStroke {
                    plane,
                    layer,
                    grid,
                    cells,
                    expected,
                    ..
                } => Action::PaintStroke {
                    plane,
                    layer,
                    grid,
                    cells,
                    proto,
                    by_terrain: true,
                    expected,
                },
                Action::FillTerrain {
                    plane,
                    layer,
                    grid,
                    x,
                    y,
                    contiguous,
                    expected,
                    ..
                } => Action::FillTerrain {
                    plane,
                    layer,
                    grid,
                    x,
                    y,
                    proto,
                    contiguous,
                    by_terrain: true,
                    expected,
                },
                other => panic!("not a stroke or a fill: {other:?}"),
            };
            let encoded = encode_action(&matched).unwrap();
            assert_eq!(encoded["by_terrain"], json!(true));
            round_trip(&matched);
        }
    }
}

#[test]
fn check_walkable_is_written_only_when_true() {
    let plain = edit(22, [7; 32]);
    let text = encode_action(&plain).unwrap().to_string();
    assert!(!text.contains("walkable"), "{text}");
    assert_eq!(read(&text).unwrap(), plain);
    let Action::RampHeights {
        plane,
        layer,
        from,
        to,
        radius,
        from_height,
        to_height,
        expected,
        ..
    } = plain
    else {
        panic!("not a ramp");
    };
    let checked = Action::RampHeights {
        plane,
        layer,
        from,
        to,
        radius,
        from_height,
        to_height,
        check_walkable: true,
        expected,
    };
    let encoded = encode_action(&checked).unwrap();
    assert_eq!(encoded["check_walkable"], json!(true));
    let mut without: Value = encoded.clone();
    without.as_object_mut().unwrap().remove("check_walkable");
    assert_eq!(without.to_string(), text);
    round_trip(&checked);
    // A ramp the engine could never record has no form; each fault is
    // named for itself, the radius and heights before the points.
    for (from, to, radius, height, message) in [
        (
            [1, 1],
            [1, 1],
            0,
            1,
            "a ramp's from and to are two different cells",
        ),
        (
            [0, 0],
            [4097, 0],
            0,
            1,
            "a ramp's from and to are at most 4096 cells apart along x and along y",
        ),
        (
            [0, 0],
            [4097, 0],
            9,
            1,
            "a ramp radius is an integer from 0 to 8",
        ),
        (
            [0, 0],
            [4, 0],
            9,
            1,
            "a ramp radius is an integer from 0 to 8",
        ),
        (
            [1, 1],
            [1, 1],
            0,
            1025,
            "a ramp end height is an integer from -1024 to 1024",
        ),
        (
            [0, 0],
            [4, 0],
            0,
            -1025,
            "a ramp end height is an integer from -1024 to 1024",
        ),
    ] {
        let bad = Action::RampHeights {
            plane: "p".into(),
            layer: 0,
            from,
            to,
            radius,
            from_height: 0,
            to_height: height,
            check_walkable: false,
            expected: [0; 32],
        };
        let error = encode_action(&bad).unwrap_err();
        assert_eq!(error.code(), RefusalCode::ActionInvalid);
        assert_eq!(error.message(), message, "{bad:?}");
    }
}

/// The edit actions of every kind, in an order in which each applies
/// after the ones before it on the neutral fixture; the fill twice, once
/// as a fill and once as a replace.
const KINDS: usize = 29;
#[allow(clippy::too_many_lines)]
fn edit(kind: usize, expected: [u8; 32]) -> Action {
    let main = || String::from("main");
    match kind {
        0 => Action::Move {
            uid: "marker_1".into(),
            x: 4,
            y: 2,
            expected,
        },
        1 => Action::SetField {
            uid: "marker_1".into(),
            field: "label".into(),
            value: json!("Renamed \"marker\" \\ \u{e9}"),
            expected,
        },
        2 => Action::Paint {
            plane: main(),
            layer: 0,
            grid: "floor".into(),
            x: 0,
            y: 0,
            proto: Some("sand".into()),
            expected,
        },
        3 => Action::PaintStroke {
            plane: main(),
            layer: 0,
            grid: "floor".into(),
            cells: vec![[0, 1], [1, 1]],
            proto: Some("sand".into()),
            by_terrain: false,
            expected,
        },
        4 => Action::PaintZones {
            plane: main(),
            layer: 0,
            cells: vec![[6, 0]],
            zone: Some("path".into()),
            expected,
        },
        5 => Action::Remove {
            uid: "marker_2".into(),
            expected,
        },
        6 => Action::Place {
            plane: main(),
            layer: 0,
            x: 2,
            y: 2,
            proto: "marker".into(),
            facing: None,
            look: None,
            expected,
        },
        7 => Action::RenameZone {
            plane: main(),
            zone: "path".into(),
            name: Some("Trail".into()),
            expected,
        },
        8 => Action::SetZoneParent {
            plane: main(),
            zone: "path".into(),
            parent: Some("meadow".into()),
            expected,
        },
        9 => Action::CreateZone {
            plane: main(),
            zone: "camp".into(),
            name: Some("Camp".into()),
            parent: None,
            expected,
        },
        10 => Action::DeleteZone {
            plane: main(),
            zone: "spare".into(),
            expected,
        },
        11 => Action::CreateAnchor {
            plane: main(),
            anchor: "camp".into(),
            x: 2,
            y: 2,
            expected,
        },
        12 => Action::MoveAnchor {
            plane: main(),
            anchor: "arrival".into(),
            x: 6,
            y: 3,
            expected,
        },
        13 => Action::DeleteAnchor {
            plane: main(),
            anchor: "lookout".into(),
            expected,
        },
        14 => Action::SetPortal {
            uid: "gate_west".into(),
            target: Some(PortalTarget::Anchor {
                plane: main(),
                anchor: "arrival".into(),
            }),
            expected,
        },
        // The sand block east of x = 4, not the sand painted at x < 2.
        15 => Action::FillTerrain {
            plane: main(),
            layer: 0,
            grid: "floor".into(),
            x: 5,
            y: 0,
            proto: Some("grass".into()),
            contiguous: true,
            by_terrain: false,
            expected,
        },
        // Every sand cell left in the view.
        16 => Action::FillTerrain {
            plane: main(),
            layer: 0,
            grid: "floor".into(),
            x: 1,
            y: 1,
            proto: Some("grass".into()),
            contiguous: false,
            by_terrain: false,
            expected,
        },
        // Speckle over the now all-grass west half of the view.
        17 => Action::ScatterTerrain {
            plane: main(),
            layer: 0,
            grid: "floor".into(),
            cells: (0..4).flat_map(|x| (0..6).map(move |y| [x, y])).collect(),
            palette: "speckle".into(),
            seed: 1234,
            expected,
        },
        // Raise the view's top two rows, which have no height grid yet.
        18 => Action::AdjustHeights {
            plane: main(),
            layer: 0,
            cells: (0..8).flat_map(|x| (0..2).map(move |y| [x, y])).collect(),
            amount: 5,
            walkable: false,
            expected,
        },
        // Smooth the view's rows 1 to 3, across the raised edge.
        19 => Action::SmoothHeights {
            plane: main(),
            layer: 0,
            cells: (0..8).flat_map(|x| (1..4).map(move |y| [x, y])).collect(),
            kernel: 1,
            walkable: false,
            expected,
        },
        // A stamp: two markers on one tile, a stone and a bush near them.
        20 => Action::PlaceObjects {
            plane: main(),
            layer: 0,
            x: 5,
            y: 3,
            objects: stamp_objects(),
            expected,
        },
        // A ramp across the view, from 0 to 6.
        22 => Action::RampHeights {
            plane: main(),
            layer: 0,
            from: [0, 2],
            to: [7, 3],
            radius: 1,
            from_height: 0,
            to_height: 6,
            check_walkable: false,
            expected,
        },
        // A cliff across the view: rows below row 4 drop to -3.
        23 => Action::CliffHeights {
            plane: main(),
            layer: 0,
            from: [0, 4],
            to: [7, 4],
            radius: 1,
            drop: Side::Right,
            top: 5,
            bottom: -3,
            expected,
        },
        // Remove the gates and markers on four tiles.
        24 => Action::RemoveObjects {
            plane: main(),
            layer: 0,
            cells: vec![[0, 3], [1, 4], [3, 2], [7, 0]],
            protos: Some(vec!["gate".into(), "marker".into()]),
            skip_layers: None,
            expected,
        },
        // A graded road with a palette bank along row 4 and up column 6.
        25 => Action::DrawRoad {
            plane: main(),
            layer: 0,
            points: vec![[0, 4], [6, 4], [6, 1]],
            heights: Some(vec![0, 3, 3]),
            style: "cobble".into(),
            radius: None,
            seed: Some(77),
            check_walkable: false,
            by_terrain: false,
            expected,
        },
        26 => Action::Reorder {
            uid: "marker_1".into(),
            to: StackMove::Bottom,
            expected,
        },
        27 => Action::SetSubLayer {
            uid: "marker_1".into(),
            sub_layer: -3,
            expected,
        },
        // Stones and bushes around the middle, on grass and sand only.
        28 => Action::ScatterObjects {
            plane: main(),
            layer: 0,
            cells: (2..6).flat_map(|x| (1..5).map(move |y| [x, y])).collect(),
            scatter: ObjectScatter {
                entries: vec![scatter_entry("stone", 2), scatter_entry("bush", 1)],
                density: 900,
                distance: 2,
                ground: Some(ScatterGround {
                    grid: "floor".into(),
                    values: vec!["grass".into(), "sand".into()],
                }),
            },
            seed: 4_000_000_000,
            expected,
        },
        // Flatten the view's top three rows to -2.
        _ => Action::FlattenHeights {
            plane: main(),
            layer: 0,
            cells: (0..8).flat_map(|x| (0..3).map(move |y| [x, y])).collect(),
            target: -2,
            walkable: false,
            expected,
        },
    }
}

fn scatter_entry(proto: &str, weight: u32) -> ScatterEntry {
    ScatterEntry {
        proto: proto.into(),
        look: None,
        weight,
    }
}

/// The members of the stamp of [`edit`]'s kind 20.
fn stamp_objects() -> Vec<StampObject> {
    [
        ("marker", [0, 0]),
        ("stone", [1, 1]),
        ("marker", [0, 0]),
        ("bush", [-1, 1]),
    ]
    .into_iter()
    .map(|(proto, offset)| StampObject {
        proto: proto.into(),
        offset,
        look: None,
    })
    .collect()
}

#[test]
fn a_revision_is_exactly_64_lowercase_hexadecimal_digits() {
    let digits = "0123456789abcdef".repeat(4);
    let action =
        |expected: &str| format!(r#"{{"kind":"remove","uid":"marker_1","expected":"{expected}"}}"#);
    assert!(read(&action(&digits)).is_ok());
    for other in [
        digits.to_uppercase(),
        digits[..63].to_owned(),
        format!("{digits}0"),
        format!("{}g", &digits[..63]),
        format!(" {}", &digits[1..]),
    ] {
        assert_eq!(
            read(&action(&other)),
            Err(RefusalCode::ActionInvalid),
            "{other}"
        );
    }
}

/// An erase is `proto: null` on `paint`, `paint_stroke` and `fill_terrain`
/// (decisions/0014-erase.md): it round trips as itself, a string `proto`
/// reads exactly as before, the member stays required, and no other kind
/// takes a null `proto`.
#[test]
fn an_erase_is_a_null_proto_on_the_three_ground_kinds() {
    let expected = [9; 32];
    let erases = [
        Action::Paint {
            plane: "main".into(),
            layer: 0,
            grid: "floor".into(),
            x: 1,
            y: 2,
            proto: None,
            expected,
        },
        Action::PaintStroke {
            plane: "main".into(),
            layer: 0,
            grid: "floor".into(),
            cells: vec![[0, 0], [0, 1]],
            proto: None,
            by_terrain: false,
            expected,
        },
        Action::FillTerrain {
            plane: "main".into(),
            layer: 0,
            grid: "floor".into(),
            x: 1,
            y: 2,
            proto: None,
            contiguous: false,
            by_terrain: false,
            expected,
        },
    ];
    let hex = "09".repeat(32);
    let texts = [
        format!(
            r#"{{"expected":"{hex}","grid":"floor","kind":"paint","layer":0,"plane":"main","proto":null,"x":1,"y":2}}"#
        ),
        format!(
            r#"{{"cells":[[0,0],[0,1]],"expected":"{hex}","grid":"floor","kind":"paint_stroke","layer":0,"plane":"main","proto":null}}"#
        ),
        format!(
            r#"{{"contiguous":false,"expected":"{hex}","grid":"floor","kind":"fill_terrain","layer":0,"plane":"main","proto":null,"x":1,"y":2}}"#
        ),
    ];
    for (action, text) in erases.iter().zip(&texts) {
        round_trip(action);
        assert_eq!(encode_action(action).unwrap().to_string(), *text);
        // The same action with a value is the form clients always sent.
        let painted = text.replace(r#""proto":null"#, r#""proto":"sand""#);
        let read_back = read(&painted).unwrap();
        assert!(matches!(
            read_back,
            Action::Paint { proto: Some(ref proto), .. }
                | Action::PaintStroke { proto: Some(ref proto), .. }
                | Action::FillTerrain { proto: Some(ref proto), .. } if proto == "sand"
        ));
        // `proto` is still required, and still a string when not null.
        let mut missing: Value = serde_json::from_str(text).unwrap();
        missing.as_object_mut().unwrap().remove("proto");
        assert_eq!(read(&missing.to_string()), Err(RefusalCode::ActionInvalid));
        let number = text.replace(r#""proto":null"#, r#""proto":7"#);
        assert_eq!(read(&number), Err(RefusalCode::ActionInvalid));
    }
    // A placement's prototype is not optional.
    let mut place = encode_action(&Action::Place {
        plane: "main".into(),
        layer: 0,
        x: 1,
        y: 1,
        proto: "marker".into(),
        facing: None,
        look: None,
        expected,
    })
    .unwrap();
    place["proto"] = Value::Null;
    assert_eq!(read(&place.to_string()), Err(RefusalCode::ActionInvalid));
}

/// A cliff (decisions/0017-cliff.md) has one form: every member present,
/// `drop` named, and no optional member. A cliff the engine could never
/// record has no form; each fault is named for itself, in the decoder's
/// order: the radius and heights, then the points, then the order of the
/// heights.
#[test]
#[allow(clippy::too_many_lines)]
fn a_cliff_has_one_form_and_names_each_fault() {
    let plain = edit(23, [7; 32]);
    let encoded = encode_action(&plain).unwrap();
    assert_eq!(encoded["drop"], json!("right"));
    assert!(!encoded.to_string().contains("walkable"));
    round_trip(&plain);
    let message = |value: &Value| {
        let text = value.to_string();
        let document = jsonc::Document::parse(&text, &jsonc::Limits::default()).unwrap();
        decode_action(document.root())
            .unwrap_err()
            .message()
            .to_owned()
    };
    let with = |changes: &[(&str, Value)]| {
        let mut changed = encoded.clone();
        for (key, value) in changes {
            changed[*key] = value.clone();
        }
        changed
    };
    for (changes, expected) in [
        (
            vec![("to", json!([0, 4]))],
            "a cliff's from and to are two different cells",
        ),
        (
            vec![("to", json!([4097, 4]))],
            "a cliff's from and to are at most 4096 cells apart along x and along y",
        ),
        (
            vec![("to", json!([0, 4])), ("radius", json!(9))],
            "a cliff radius is an integer from 1 to 8",
        ),
        (
            vec![("radius", json!(0)), ("top", json!(1025))],
            "a cliff radius is an integer from 1 to 8",
        ),
        (
            vec![("drop", json!("up")), ("top", json!(1025))],
            "a cliff drop is \"left\" or \"right\"",
        ),
        (
            vec![("to", json!([0, 4])), ("top", json!(1025))],
            "a cliff top or bottom is an integer from -1024 to 1024",
        ),
        (
            vec![("to", json!([0, 4])), ("top", json!(-3))],
            "a cliff's from and to are two different cells",
        ),
        (
            vec![("top", json!(-3))],
            "a cliff's top is above its bottom: top -3 is not above bottom -3",
        ),
    ] {
        let value = with(&changes);
        assert_eq!(message(&value), expected, "{value}");
    }
    // The writer refuses what the reader refuses, with the same message.
    for (from, to, radius, top, bottom, expected) in [
        (
            [1, 1],
            [1, 1],
            1,
            1,
            0,
            "a cliff's from and to are two different cells",
        ),
        (
            [1, 1],
            [1, 1],
            9,
            1,
            0,
            "a cliff radius is an integer from 1 to 8",
        ),
        (
            [1, 1],
            [1, 1],
            1,
            1025,
            0,
            "a cliff top or bottom is an integer from -1024 to 1024",
        ),
        (
            [0, 0],
            [4097, 0],
            1,
            1,
            0,
            "a cliff's from and to are at most 4096 cells apart along x and along y",
        ),
        (
            [1, 1],
            [1, 1],
            1,
            0,
            0,
            "a cliff's from and to are two different cells",
        ),
        (
            [0, 0],
            [1, 0],
            1,
            0,
            0,
            "a cliff's top is above its bottom: top 0 is not above bottom 0",
        ),
        (
            [1, 1],
            [1, 1],
            0,
            1025,
            0,
            "a cliff radius is an integer from 1 to 8",
        ),
    ] {
        let bad = Action::CliffHeights {
            plane: "p".into(),
            layer: 0,
            from,
            to,
            radius,
            drop: Side::Left,
            top,
            bottom,
            expected: [0; 32],
        };
        let error = encode_action(&bad).unwrap_err();
        assert_eq!(error.code(), RefusalCode::ActionInvalid);
        assert_eq!(error.message(), expected, "{bad:?}");
    }
}

/// An area removal (decisions/0018-remove-objects.md) has one form:
/// `protos` is `null` or 1 to 64 distinct strings in increasing order.
/// Each fault is named for itself, in the decoder's order: the plane, the
/// layer, the cells (count, cells, order), then the filter (its kind, its
/// count, each string, its order).
#[test]
#[allow(clippy::too_many_lines)]
fn an_area_removal_has_one_form_and_names_each_fault() {
    let plain = edit(24, [7; 32]);
    let encoded = encode_action(&plain).unwrap();
    assert_eq!(encoded["protos"], json!(["gate", "marker"]));
    round_trip(&plain);
    let message = |value: &Value| {
        let text = value.to_string();
        let document = jsonc::Document::parse(&text, &jsonc::Limits::default()).unwrap();
        let error = decode_action(document.root()).unwrap_err();
        (error.code(), error.message().to_owned())
    };
    let with = |changes: &[(&str, Value)]| {
        let mut changed = encoded.clone();
        for (key, value) in changes {
            changed[*key] = value.clone();
        }
        changed
    };
    let many: Vec<String> = (0..=limits::FILTER_PROTOS)
        .map(|index| format!("p{index:03}"))
        .collect();
    for (changes, code, expected) in [
        (
            vec![("protos", json!([]))],
            RefusalCode::ActionInvalid,
            "an object filter names at least one prototype; null is every granted prototype",
        ),
        (
            vec![("protos", json!(many))],
            RefusalCode::ActionBudget,
            "an object filter names at most 64 prototypes",
        ),
        (
            vec![("protos", json!(["marker", "gate"]))],
            RefusalCode::ActionInvalid,
            "an object filter's prototypes are distinct and in increasing order",
        ),
        (
            vec![("protos", json!(["gate", "gate"]))],
            RefusalCode::ActionInvalid,
            "an object filter's prototypes are distinct and in increasing order",
        ),
        (
            vec![("protos", json!(["gate", 1]))],
            RefusalCode::ActionInvalid,
            "an object filter's prototypes are strings",
        ),
        (
            vec![("protos", json!(["x".repeat(limits::TEXT_BYTES + 1)]))],
            RefusalCode::ActionBudget,
            "an action string is too long",
        ),
        (
            vec![("protos", json!("gate"))],
            RefusalCode::ActionInvalid,
            "action member protos is an array of prototypes or null",
        ),
        // The cells before the filter.
        (
            vec![("cells", json!([[1, 0], [0, 0]])), ("protos", json!([]))],
            RefusalCode::ActionInvalid,
            "a stroke's cells are distinct and in increasing order",
        ),
        (
            vec![("cells", json!([])), ("protos", json!([]))],
            RefusalCode::ActionInvalid,
            "a stroke has at least one cell",
        ),
    ] {
        let value = with(&changes);
        assert_eq!(message(&value), (code, expected.to_owned()), "{value}");
    }
    // Every member is present, null for every granted prototype, and no
    // optional member is taken.
    let mut without = encoded.clone();
    without.as_object_mut().unwrap().remove("protos");
    assert_eq!(read(&without.to_string()), Err(RefusalCode::ActionInvalid));
    for member in ["walkable", "check_walkable", "by_terrain"] {
        assert_eq!(
            read(&with(&[(member, json!(true))]).to_string()),
            Err(RefusalCode::ActionInvalid)
        );
    }
    assert!(matches!(
        read(&with(&[("protos", Value::Null)]).to_string()),
        Ok(Action::RemoveObjects { protos: None, .. })
    ));
    // The writer refuses what the reader refuses, with the same message.
    for (protos, expected) in [
        (
            Vec::new(),
            "an object filter names at least one prototype; null is every granted prototype",
        ),
        (
            vec!["marker".to_owned(), "gate".to_owned()],
            "an object filter's prototypes are distinct and in increasing order",
        ),
    ] {
        let Action::RemoveObjects {
            plane,
            layer,
            cells,
            expected: revision,
            ..
        } = plain.clone()
        else {
            unreachable!()
        };
        let bad = Action::RemoveObjects {
            plane,
            layer,
            cells,
            protos: Some(protos),
            skip_layers: None,
            expected: revision,
        };
        assert_eq!(encode_action(&bad).unwrap_err().message(), expected);
    }
}

/// A styled road (decisions/0019-draw-road.md) has one form: `heights`,
/// `radius` and `seed` are `null` or their values, and `check_walkable` and
/// `by_terrain` are written only as `true`, each on its own or both. Each
/// fault is named for itself, in the decoder's order: the plane, the layer,
/// the points (count, cells, repeats, distance), the heights (kind, count,
/// each value), the style, the radius, then the seed.
#[test]
#[allow(clippy::too_many_lines)]
fn a_road_has_one_form_and_names_each_fault() {
    let plain = edit(25, [7; 32]);
    let encoded = encode_action(&plain).unwrap();
    assert!(!encoded.to_string().contains("walkable"));
    assert!(!encoded.to_string().contains("by_terrain"));
    assert_eq!(encoded["radius"], Value::Null);
    round_trip(&plain);
    for (check_walkable, by_terrain) in [(true, false), (false, true), (true, true)] {
        let Action::DrawRoad {
            plane,
            layer,
            points,
            heights,
            style,
            radius,
            seed,
            expected,
            ..
        } = plain.clone()
        else {
            unreachable!()
        };
        let flagged = Action::DrawRoad {
            plane,
            layer,
            points,
            heights,
            style,
            radius,
            seed,
            check_walkable,
            by_terrain,
            expected,
        };
        let value = encode_action(&flagged).unwrap();
        assert_eq!(value.get("check_walkable").is_some(), check_walkable);
        assert_eq!(value.get("by_terrain").is_some(), by_terrain);
        round_trip(&flagged);
    }
    let decoded = |value: &Value| {
        let text = value.to_string();
        let document = jsonc::Document::parse(&text, &jsonc::Limits::default()).unwrap();
        decode_action(document.root())
    };
    let with = |changes: &[(&str, Value)]| {
        let mut changed = encoded.clone();
        for (key, value) in changes {
            changed[*key] = value.clone();
        }
        changed
    };
    let points = |count: usize| {
        json!(
            (0..count)
                .map(|index| [0, i64::try_from(index % 2).unwrap()])
                .collect::<Vec<_>>()
        )
    };
    for (changes, code, expected) in [
        (
            vec![("points", points(257)), ("heights", json!(7))],
            RefusalCode::ActionBudget,
            "a road has too many points",
        ),
        (
            vec![("points", json!([[0, 0]])), ("heights", json!([0]))],
            RefusalCode::ActionInvalid,
            "a road has at least two points",
        ),
        (
            vec![("points", json!([[0, 0], [0.5, 1]]))],
            RefusalCode::ActionInvalid,
            "a cell is two integers",
        ),
        (
            vec![
                ("points", json!([[0, 0], [0, 0], [1, 0]])),
                ("style", json!(7)),
            ],
            RefusalCode::ActionInvalid,
            "a road never has the same point twice in a row",
        ),
        (
            vec![("points", json!([[0, 0], [4097, 0], [1, 0]]))],
            RefusalCode::ActionInvalid,
            "a road's consecutive points are at most 4096 cells apart along x and along y",
        ),
        (
            vec![("points", json!([[0, 0], [1366, 0], [0, 0], [1366, 0]]))],
            RefusalCode::ActionBudget,
            "a road's line covers 4099 tiles over all its segments, more than 4096",
        ),
        (
            vec![("heights", json!({"a": 1})), ("radius", json!(9))],
            RefusalCode::ActionInvalid,
            "action member heights is an array of integers or null",
        ),
        (
            vec![("heights", json!([0, 1])), ("radius", json!(9))],
            RefusalCode::ActionInvalid,
            "a road records one height per point",
        ),
        (
            vec![("heights", json!([0, 1025, 0]))],
            RefusalCode::ActionInvalid,
            "a road height is an integer from -1024 to 1024",
        ),
        (
            vec![("heights", json!([0, "1", 0]))],
            RefusalCode::ActionInvalid,
            "a road height is an integer from -1024 to 1024",
        ),
        (
            vec![("style", json!(null)), ("radius", json!(9))],
            RefusalCode::ActionInvalid,
            "action member style is a string",
        ),
        (
            vec![("radius", json!(9)), ("seed", json!(-1))],
            RefusalCode::ActionInvalid,
            "a road radius is null or an integer from 0 to 8",
        ),
        (
            vec![("seed", json!(-1))],
            RefusalCode::ActionInvalid,
            "action member seed is outside the seed range",
        ),
        (
            vec![("check_walkable", json!(false))],
            RefusalCode::ActionInvalid,
            "action member check_walkable is written only as true: leave it out for false",
        ),
        (
            vec![("by_terrain", json!(null))],
            RefusalCode::ActionInvalid,
            "action member by_terrain is written only as true: leave it out for false",
        ),
        (
            vec![("walkable", json!(true))],
            RefusalCode::ActionInvalid,
            "an action has exactly the members of its kind",
        ),
    ] {
        let value = with(&changes);
        let error = decoded(&value).unwrap_err();
        assert_eq!(error.code(), code, "{value}");
        assert_eq!(error.message(), expected, "{value}");
    }
    // A missing member is a different form.
    let mut missing = encoded.clone();
    missing.as_object_mut().unwrap().remove("seed");
    assert_eq!(
        decoded(&missing).unwrap_err().message(),
        "an action has exactly the members of its kind"
    );
    // The writer refuses what the reader refuses, with the same message.
    let road =
        |points: Vec<[i64; 2]>, heights: Option<Vec<i32>>, radius: Option<u16>| Action::DrawRoad {
            plane: "p".into(),
            layer: 0,
            points,
            heights,
            style: "s".into(),
            radius,
            seed: None,
            check_walkable: false,
            by_terrain: false,
            expected: [0; 32],
        };
    for (bad, code, expected) in [
        (
            road((0..257).map(|index| [0, index % 2]).collect(), None, None),
            RefusalCode::ActionBudget,
            "a road has too many points",
        ),
        (
            road(vec![[0, 0]], None, None),
            RefusalCode::ActionInvalid,
            "a road has at least two points",
        ),
        (
            road(vec![[0, 0], [0, 0]], Some(vec![0]), None),
            RefusalCode::ActionInvalid,
            "a road never has the same point twice in a row",
        ),
        (
            road(vec![[0, 0], [0, 4097]], None, None),
            RefusalCode::ActionInvalid,
            "a road's consecutive points are at most 4096 cells apart along x and along y",
        ),
        (
            road(vec![[0, 0], [1366, 0], [0, 0], [1366, 0]], None, Some(9)),
            RefusalCode::ActionBudget,
            "a road's line covers 4099 tiles over all its segments, more than 4096",
        ),
        (
            road(vec![[0, 0], [MAX + 1, 0]], None, None),
            RefusalCode::ActionInvalid,
            "a road's consecutive points are at most 4096 cells apart along x and along y",
        ),
        (
            road(vec![[MAX, 0], [MAX + 1, 0]], None, None),
            RefusalCode::ActionInvalid,
            "a coordinate is outside the World integer range",
        ),
        (
            road(vec![[0, 0], [0, 1]], Some(vec![0]), Some(9)),
            RefusalCode::ActionInvalid,
            "a road records one height per point",
        ),
        (
            road(vec![[0, 0], [0, 1]], Some(vec![0, -1025]), None),
            RefusalCode::ActionInvalid,
            "a road height is an integer from -1024 to 1024",
        ),
        (
            road(vec![[0, 0], [0, 1]], None, Some(9)),
            RefusalCode::ActionInvalid,
            "a road radius is null or an integer from 0 to 8",
        ),
    ] {
        let error = encode_action(&bad).unwrap_err();
        assert_eq!(error.code(), code, "{bad:?}");
        assert_eq!(error.message(), expected, "{bad:?}");
    }
}

/// An area removal's `skip_layers` (ADR 0021, E3) is written only when
/// some layers are skipped: 1 to the engine's bound of strings, distinct
/// and in increasing order; every fault is refused by the reader and the
/// writer alike. Whether each is a render layer is the engine's check.
#[test]
fn an_area_removal_skips_layers_only_as_a_sorted_list_of_names() {
    let plain = edit(24, [7; 32]);
    let Action::RemoveObjects {
        plane,
        layer,
        cells,
        protos,
        expected,
        ..
    } = plain.clone()
    else {
        unreachable!()
    };
    let skipping = |layers: Vec<String>| Action::RemoveObjects {
        plane: plane.clone(),
        layer,
        cells: cells.clone(),
        protos: protos.clone(),
        skip_layers: Some(layers),
        expected,
    };
    // Absent is None; present round trips, at the bound too.
    assert!(encode_action(&plain).unwrap().get("skip_layers").is_none());
    let one = skipping(vec!["sys".into()]);
    assert_eq!(encode_action(&one).unwrap()["skip_layers"], json!(["sys"]));
    round_trip(&one);
    let most: Vec<String> = (0..limits::SKIP_LAYERS)
        .map(|index| format!("l{index:03}"))
        .collect();
    round_trip(&skipping(most.clone()));
    let encoded = encode_action(&one).unwrap();
    let with = |value: Value| {
        let mut changed = encoded.clone();
        changed["skip_layers"] = value;
        changed.to_string()
    };
    let mut too_many = most;
    too_many.push("l999".into());
    for (value, code) in [
        (json!([]), RefusalCode::ActionInvalid),
        (json!(["sys", "item"]), RefusalCode::ActionInvalid),
        (json!(["sys", "sys"]), RefusalCode::ActionInvalid),
        (json!([3]), RefusalCode::ActionInvalid),
        (json!("sys"), RefusalCode::ActionInvalid),
        (Value::Null, RefusalCode::ActionInvalid),
        (json!(true), RefusalCode::ActionInvalid),
        (json!(too_many.clone()), RefusalCode::ActionBudget),
    ] {
        assert_eq!(read(&with(value.clone())), Err(code), "{value}");
    }
    // The reader and the writer find the same fault first, in the order
    // `protos` is checked: the count, then each string, then the order.
    let long = "x".repeat(limits::TEXT_BYTES + 1);
    let mut long_and_many = too_many.clone();
    long_and_many[0].clone_from(&long);
    for (layers, code) in [
        (Vec::new(), RefusalCode::ActionInvalid),
        (too_many, RefusalCode::ActionBudget),
        (long_and_many, RefusalCode::ActionBudget),
        (
            vec!["sys".to_owned(), "item".to_owned()],
            RefusalCode::ActionInvalid,
        ),
        // Out of order and too long: the string comes first.
        (
            vec!["sys".to_owned(), long.clone()],
            RefusalCode::ActionBudget,
        ),
        (vec![long, "a".to_owned()], RefusalCode::ActionBudget),
    ] {
        let written = encode_action(&skipping(layers.clone())).unwrap_err();
        assert_eq!(written.code(), code, "{layers:?}");
        assert_eq!(read(&with(json!(layers))), Err(code), "{layers:?}");
    }
    // Only an area removal takes it.
    let mut other = encode_action(&edit(0, [7; 32])).unwrap();
    other["skip_layers"] = json!(["sys"]);
    assert_eq!(read(&other.to_string()), Err(RefusalCode::ActionInvalid));
}

/// A placement's `facing` (ADR 0022) is written only when given, as a
/// string; whether the prototype's catalog member offers it is the
/// engine's check.
#[test]
fn a_placement_holds_a_facing_only_as_a_string_when_given() {
    let place = |facing: Option<&str>| Action::Place {
        plane: "main".into(),
        layer: 0,
        x: 3,
        y: -2,
        proto: "chair".into(),
        facing: facing.map(str::to_owned),
        look: None,
        expected: [7; 32],
    };
    let plain = encode_action(&place(None)).unwrap();
    assert!(plain.get("facing").is_none());
    round_trip(&place(None));
    let faced = encode_action(&place(Some("e"))).unwrap();
    assert_eq!(faced["facing"], json!("e"));
    round_trip(&place(Some("e")));
    for value in [Value::Null, json!(3), json!(["e"]), json!(true)] {
        let mut changed = faced.clone();
        changed["facing"] = value.clone();
        assert_eq!(
            read(&changed.to_string()),
            Err(RefusalCode::ActionInvalid),
            "{value}"
        );
    }
    let mut long = faced.clone();
    long["facing"] = json!("x".repeat(limits::TEXT_BYTES + 1));
    assert!(read(&long.to_string()).is_err());
    // Only a placement takes it.
    let mut other = encode_action(&edit(0, [7; 32])).unwrap();
    other["facing"] = json!("e");
    assert_eq!(read(&other.to_string()), Err(RefusalCode::ActionInvalid));
}

/// A look (ADR 0025) is written as `mix` or `variant`, as World writes it
/// on an object, only when given and never both.
#[test]
fn a_look_is_a_mix_or_a_variant_and_left_out_without_one() {
    use tilewright_source::VariantChoice::{Mix, Variant};
    let set = |look| Action::SetLook {
        uid: "tree_1".into(),
        look,
        expected: [7; 32],
    };
    let place = |look| Action::Place {
        plane: "main".into(),
        layer: 0,
        x: 3,
        y: -2,
        proto: "pine".into(),
        facing: None,
        look,
        expected: [7; 32],
    };
    for (look, member) in [
        (None, None),
        (Some(Mix("grove".into())), Some(("mix", "grove"))),
        (Some(Variant("old".into())), Some(("variant", "old"))),
    ] {
        for action in [set(look.clone()), place(look)] {
            round_trip(&action);
            let encoded = encode_action(&action).unwrap();
            for name in ["mix", "variant"] {
                let expected = member.filter(|(set, _)| *set == name);
                assert_eq!(
                    encoded.get(name),
                    expected.map(|(_, id)| json!(id)).as_ref()
                );
            }
            let mut both = encoded.clone();
            both["mix"] = json!("grove");
            both["variant"] = json!("old");
            assert_eq!(read(&both.to_string()), Err(RefusalCode::ActionInvalid));
            for value in [Value::Null, json!(3), json!(true)] {
                let mut wrong = encoded.clone();
                wrong.as_object_mut().unwrap().remove("variant");
                wrong["mix"] = value;
                assert_eq!(read(&wrong.to_string()), Err(RefusalCode::ActionInvalid));
            }
        }
    }
    // An entry of an object scatter says it the same way.
    for look in [None, Some(Mix("grove".into())), Some(Variant("old".into()))] {
        let member = match &look {
            None => json!({}),
            Some(Mix(id)) => json!({"mix": id}),
            Some(Variant(id)) => json!({"variant": id}),
        };
        let mut action = edit(28, [7; 32]);
        let Action::ScatterObjects { scatter, .. } = &mut action else {
            panic!("not a scatter: {action:?}");
        };
        scatter.entries[0].look = look;
        round_trip(&action);
        let mut entry = encode_action(&action).unwrap()["entries"][0].clone();
        entry.as_object_mut().unwrap().remove("proto");
        entry.as_object_mut().unwrap().remove("weight");
        assert_eq!(entry, member);
    }
}
