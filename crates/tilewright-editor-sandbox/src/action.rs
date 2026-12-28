// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The typed JSON form of the edit [`Action`]s: an object with a `kind`
//! and exactly the members of that kind, each always present (`null` for
//! an absent option), except a height edit's `walkable`, a ramp's or a
//! road's `check_walkable` and a stroke's, fill's or road's `by_terrain`,
//! which are
//! written only as `true` and left out for `false` (so steps recorded
//! before each member existed keep their form, and each kind has one
//! form). Revisions are 64 lowercase hexadecimal digits;
//! coordinates and layers are integers within their types and the World
//! format's integer range. Selection, history and reopen actions
//! have no form: an agent sends only edits.
//!
//! This is the form the runner's `edit` request and the MCP editing
//! server's `edit` tool take (docs/SANDBOX.md, "The Action JSON form").
//! An action not in this form is refused with `action.invalid`, and one
//! over a bound with `action.budget`.
use serde_json::{Map, Number, Value, json};
use std::fmt;
use tilewright_editor_document::revision_hex as hex;
use tilewright_editor_preview::{ObjectScatter, ScatterEntry, ScatterGround};
use tilewright_editor_ui::{
    Action, PortalTarget, RefusalCode, stack_order::StackMove, stamp::StampObject,
};
use tilewright_jsonc as jsonc;
use tilewright_source::VariantChoice;

/// A refusal of an action's JSON form: a stable [`RefusalCode`]
/// (`action.invalid` or `action.budget`) and a message written here. Messages
/// never quote world or action text.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActionError {
    code: RefusalCode,
    message: String,
}

impl ActionError {
    #[must_use]
    pub const fn code(&self) -> RefusalCode {
        self.code
    }
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ActionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ActionError {}

fn invalid(message: impl Into<String>) -> ActionError {
    ActionError {
        code: RefusalCode::ActionInvalid,
        message: message.into(),
    }
}
fn budget(message: impl Into<String>) -> ActionError {
    ActionError {
        code: RefusalCode::ActionBudget,
        message: message.into(),
    }
}

/// Every bound of an action's JSON form, in one place.
pub mod limits {
    /// Most bytes of a string in an action (a uid, plane, grid, prototype,
    /// field, zone, anchor or display name).
    pub const TEXT_BYTES: usize = 4096;
    /// Most cells of a stroke action: the brush's own limit.
    pub const CELLS: usize = tilewright_editor_ui::brush::MAXIMUM_STROKE_CELLS;
    /// Most objects of a stamp (`place_objects`): the engine's own bound.
    pub const STAMP_OBJECTS: usize = tilewright_editor_ui::stamp::MAXIMUM_STAMP_OBJECTS;
    /// The largest offset of a stamp object from its anchor tile, on
    /// either axis and either way: the engine's own bound.
    pub const STAMP_OFFSET: i64 = tilewright_editor_ui::stamp::MAXIMUM_STAMP_OFFSET;
    /// Most entries of a `scatter_objects`: the engine's own bound.
    pub const SCATTER_ENTRIES: usize = tilewright_editor_preview::MAXIMUM_SCATTER_ENTRIES;
    /// The largest `weight` of an entry: the engine's own bound.
    pub const SCATTER_WEIGHT: u32 = tilewright_editor_preview::MAXIMUM_SCATTER_WEIGHT;
    /// The largest `density`, in tiles of a thousand, and `distance`, in
    /// tiles, of a `scatter_objects`: the engine's own bounds.
    pub const SCATTER_DENSITY: u16 = tilewright_editor_preview::MAXIMUM_SCATTER_DENSITY;
    pub const SCATTER_DISTANCE: u16 = tilewright_editor_preview::MAXIMUM_SCATTER_DISTANCE;
    /// Most ground values of a `scatter_objects`: the engine's own bound.
    pub const SCATTER_GROUND: usize = tilewright_editor_preview::MAXIMUM_SCATTER_GROUND;
    /// Most objects one `scatter_objects` places: the engine's own bound.
    pub const SCATTERED_OBJECTS: usize =
        tilewright_editor_ui::scatter_objects::MAXIMUM_SCATTERED_OBJECTS;
    /// The largest `amount` of a height adjustment either way: the
    /// engine's own bound. 0 is not an amount.
    pub const HEIGHT_AMOUNT: i32 = tilewright_editor_ui::sculpt::MAXIMUM_AMOUNT;
    /// The largest flatten `target` either way: the engine's own bound.
    pub const HEIGHT_TARGET: i32 = tilewright_editor_ui::sculpt::MAXIMUM_TARGET;
    /// The largest ramp `radius`: the engine's own corridor bound.
    pub const RAMP_RADIUS: u16 = tilewright_editor_ui::corridor::MAXIMUM_RADIUS;
    /// The most steps between a ramp's `from` and `to` along either axis:
    /// the engine's own line bound.
    pub const RAMP_STEPS: u64 = tilewright_editor_ui::corridor::MAXIMUM_SEGMENT;
    /// The largest ramp `from_height` or `to_height` either way: the
    /// engine's own bound.
    pub const RAMP_HEIGHT: i32 = tilewright_editor_ui::ramp::MAXIMUM_RAMP_HEIGHT;
    /// The largest cliff `top` or `bottom` either way: the engine's own
    /// bound. A cliff's `radius` and points share the ramp's bounds.
    pub const CLIFF_HEIGHT: i32 = tilewright_editor_ui::cliff::MAXIMUM_CLIFF_HEIGHT;
    /// Most objects one `remove_objects` removes: the engine's own bound.
    pub const REMOVED_OBJECTS: usize =
        tilewright_editor_ui::remove_objects::MAXIMUM_REMOVED_OBJECTS;
    /// Most prototypes in a `remove_objects` filter: the engine's own bound.
    pub const FILTER_PROTOS: usize = tilewright_editor_ui::remove_objects::MAXIMUM_FILTER_PROTOS;
    /// The engine's most render layers a `remove_objects` skips.
    pub const SKIP_LAYERS: usize = tilewright_editor_ui::remove_objects::MAXIMUM_SKIP_LAYERS;
    /// Most points of a `draw_road`: the engine's own bound.
    pub const ROAD_POINTS: usize = tilewright_editor_ui::draw_road::MAXIMUM_ROAD_POINTS;
    /// Most tiles of a `draw_road`'s line over all its segments, each
    /// joint counted once: the engine's own bound.
    pub const ROAD_LINE_TILES: u128 = tilewright_editor_ui::draw_road::MAXIMUM_ROAD_LINE_TILES;
    /// The largest height a `draw_road` records at a point, either way:
    /// the engine's own bound.
    pub const ROAD_HEIGHT: i32 = tilewright_editor_ui::draw_road::MAXIMUM_ROAD_HEIGHT;
    /// Most wall pieces one `draw_road` places: the engine's own bound.
    pub const ROAD_WALL_PIECES: usize = tilewright_editor_ui::walls::MAXIMUM_WALL_PIECES;
    /// The only smooth `kernel` version: the engine's own.
    pub const SMOOTH_KERNEL: u32 = tilewright_editor_ui::sculpt::SMOOTH_KERNEL;
    /// Most bytes of a field value, encoded, and its deepest nesting: the
    /// engine's own field budget.
    pub const FIELD_VALUE_BYTES: usize = 64 << 10;
    pub const FIELD_VALUE_DEPTH: usize = 8;
    /// Most JSON values (each an entry of the engine's own count) in one
    /// field value, as the engine counts them: the value itself and every
    /// value nested in it.
    pub const FIELD_VALUE_ENTRIES: usize = 4096;
    /// Most members of one object in a field value: what the World format's
    /// reader allows, so a transaction carrying more could never have been
    /// accepted.
    pub const OBJECT_KEYS: usize = 256;
    /// Largest magnitude of an integer: the World format's.
    pub const INTEGER: i64 = tilewright_jsonc::MAX_SAFE_INTEGER;
}

/// The digest written as 64 lowercase hexadecimal digits, or `None`.
fn unhex(text: &str) -> Option<[u8; 32]> {
    let bytes = text.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let mut digest = [0; 32];
    for (index, pair) in bytes.chunks_exact(2).enumerate() {
        digest[index] = digit(pair[0])? << 4 | digit(pair[1])?;
    }
    Some(digest)
}

/// The JSON form of an edit action.
///
/// # Errors
/// Refuses, with `action.invalid`, an action that is not an edit, a
/// coordinate outside the World format's integer range or a string with
/// NUL, which the World format cannot hold, and, with
/// `action.budget`, a string, stroke or field value over its bound.
#[allow(clippy::too_many_lines)]
pub fn encode_action(action: &Action) -> Result<Value, ActionError> {
    let value = match action {
        Action::Move {
            uid,
            x,
            y,
            expected,
        } => {
            json!({"kind": "move", "uid": text(uid)?, "x": integer(*x)?, "y": integer(*y)?, "expected": hex(expected)})
        }
        Action::SetField {
            uid,
            field,
            value,
            expected,
        } => {
            field_value(value)?;
            json!({"kind": "set_field", "uid": text(uid)?, "field": text(field)?, "value": value, "expected": hex(expected)})
        }
        Action::Paint {
            plane,
            layer,
            grid,
            x,
            y,
            proto,
            expected,
        } => json!({"kind": "paint", "plane": text(plane)?, "layer": layer, "grid": text(grid)?,
            "x": integer(*x)?, "y": integer(*y)?, "proto": optional(proto.as_deref())?, "expected": hex(expected)}),
        Action::PaintStroke {
            plane,
            layer,
            grid,
            cells,
            proto,
            by_terrain,
            expected,
        } => true_member(
            json!({"kind": "paint_stroke", "plane": text(plane)?, "layer": layer, "grid": text(grid)?,
            "cells": encode_cells(cells)?, "proto": optional(proto.as_deref())?, "expected": hex(expected)}),
            "by_terrain",
            *by_terrain,
        ),
        Action::FillTerrain {
            plane,
            layer,
            grid,
            x,
            y,
            proto,
            contiguous,
            by_terrain,
            expected,
        } => true_member(
            json!({"kind": "fill_terrain", "plane": text(plane)?, "layer": layer, "grid": text(grid)?,
            "x": integer(*x)?, "y": integer(*y)?, "proto": optional(proto.as_deref())?, "contiguous": contiguous,
            "expected": hex(expected)}),
            "by_terrain",
            *by_terrain,
        ),
        Action::ScatterTerrain {
            plane,
            layer,
            grid,
            cells,
            palette,
            seed,
            expected,
        } => {
            json!({"kind": "scatter_terrain", "plane": text(plane)?, "layer": layer, "grid": text(grid)?,
            "cells": encode_cells(cells)?, "palette": text(palette)?, "seed": seed, "expected": hex(expected)})
        }
        Action::AdjustHeights {
            plane,
            layer,
            cells,
            amount,
            walkable,
            expected,
        } => walkable_member(
            json!({"kind": "adjust_heights", "plane": text(plane)?, "layer": layer,
                "cells": encode_cells(cells)?, "amount": height_amount(i64::from(*amount))?, "expected": hex(expected)}),
            *walkable,
        ),
        Action::FlattenHeights {
            plane,
            layer,
            cells,
            target,
            walkable,
            expected,
        } => walkable_member(
            json!({"kind": "flatten_heights", "plane": text(plane)?, "layer": layer,
                "cells": encode_cells(cells)?, "target": height_target(i64::from(*target))?, "expected": hex(expected)}),
            *walkable,
        ),
        Action::SmoothHeights {
            plane,
            layer,
            cells,
            kernel,
            walkable,
            expected,
        } => walkable_member(
            json!({"kind": "smooth_heights", "plane": text(plane)?, "layer": layer,
                "cells": encode_cells(cells)?, "kernel": smooth_kernel(i64::from(*kernel))?, "expected": hex(expected)}),
            *walkable,
        ),
        Action::RampHeights {
            plane,
            layer,
            from,
            to,
            radius,
            from_height,
            to_height,
            check_walkable,
            expected,
        } => {
            // The radius and heights before the points, as the decoder checks
            // them; the plane and coordinates are checked after.
            let radius = ramp_radius(i64::from(*radius))?;
            let from_height = ramp_height(i64::from(*from_height))?;
            let to_height = ramp_height(i64::from(*to_height))?;
            ramp_points(*from, *to)?;
            let value = json!({"kind": "ramp_heights", "plane": text(plane)?, "layer": layer,
                "from": [integer(from[0])?, integer(from[1])?], "to": [integer(to[0])?, integer(to[1])?],
                "radius": radius, "from_height": from_height, "to_height": to_height,
                "expected": hex(expected)});
            true_member(value, "check_walkable", *check_walkable)
        }
        Action::CliffHeights {
            plane,
            layer,
            from,
            to,
            radius,
            drop,
            top,
            bottom,
            expected,
        } => {
            // In the decoder's order: the radius and heights, then the
            // points, then the order of the heights; the plane and
            // coordinates are checked after.
            let radius = cliff_radius(i64::from(*radius))?;
            let top_height = cliff_height(i64::from(*top))?;
            let bottom_height = cliff_height(i64::from(*bottom))?;
            cliff_points(*from, *to)?;
            cliff_order(top_height, bottom_height)?;
            json!({"kind": "cliff_heights", "plane": text(plane)?, "layer": layer,
                "from": [integer(from[0])?, integer(from[1])?], "to": [integer(to[0])?, integer(to[1])?],
                "radius": radius, "drop": drop.name(), "top": top_height, "bottom": bottom_height,
                "expected": hex(expected)})
        }
        Action::DrawRoad {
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
        } => {
            // In the decoder's order: the points, the heights, the style,
            // the radius; the plane comes first there, and the coordinates
            // are checked as the points are written.
            let plane = text(plane)?;
            let points = encode_points(points)?;
            let heights = encode_road_heights(heights.as_deref(), points.len())?;
            let style = text(style)?;
            let radius = match radius {
                Some(radius) => Value::from(road_radius(i64::from(*radius))?),
                None => Value::Null,
            };
            let value = json!({"kind": "draw_road", "plane": plane, "layer": layer,
                "points": points, "heights": heights, "style": style, "radius": radius,
                "seed": seed, "expected": hex(expected)});
            true_member(
                true_member(value, "check_walkable", *check_walkable),
                "by_terrain",
                *by_terrain,
            )
        }
        Action::PaintZones {
            plane,
            layer,
            cells,
            zone,
            expected,
        } => json!({"kind": "paint_zones", "plane": text(plane)?, "layer": layer,
            "cells": encode_cells(cells)?, "zone": optional(zone.as_deref())?, "expected": hex(expected)}),
        Action::Remove { uid, expected } => {
            json!({"kind": "remove", "uid": text(uid)?, "expected": hex(expected)})
        }
        Action::RemoveObjects {
            plane,
            layer,
            cells,
            protos,
            skip_layers,
            expected,
        } => {
            let mut value = json!({"kind": "remove_objects", "plane": text(plane)?, "layer": layer,
                "cells": encode_cells(cells)?, "protos": encode_filter(protos.as_deref())?,
                "expected": hex(expected)});
            // Only when some layers are skipped, so other actions are as
            // before.
            if let Some(layers) = skip_layers {
                value["skip_layers"] = encode_skip_layers(layers)?;
            }
            value
        }
        Action::Place {
            plane,
            layer,
            x,
            y,
            proto,
            facing,
            look,
            expected,
        } => {
            let mut value = json!({"kind": "place", "plane": text(plane)?, "layer": layer,
                "x": integer(*x)?, "y": integer(*y)?, "proto": text(proto)?,
                "expected": hex(expected)});
            // Only with a facing (ADR 0022), so other placements are as
            // before.
            if let Some(facing) = facing {
                value["facing"] = Value::from(text(facing)?);
            }
            encode_look(&mut value, look.as_ref())?;
            value
        }
        Action::PlaceObjects {
            plane,
            layer,
            x,
            y,
            objects,
            expected,
        } => {
            json!({"kind": "place_objects", "plane": text(plane)?, "layer": layer, "x": integer(*x)?,
            "y": integer(*y)?, "objects": encode_objects(objects)?, "expected": hex(expected)})
        }
        Action::ScatterObjects {
            plane,
            layer,
            cells,
            scatter,
            seed,
            expected,
        } => {
            scatter_settings(scatter)?;
            json!({"kind": "scatter_objects", "plane": text(plane)?, "layer": layer,
                "cells": encode_cells(cells)?, "entries": encode_entries(&scatter.entries)?,
                "density": scatter.density, "distance": scatter.distance,
                "ground": encode_ground(scatter.ground.as_ref())?, "seed": seed,
                "expected": hex(expected)})
        }
        Action::RenameZone {
            plane,
            zone,
            name,
            expected,
        } => json!({"kind": "rename_zone", "plane": text(plane)?, "zone": text(zone)?,
            "name": optional(name.as_deref())?, "expected": hex(expected)}),
        Action::SetZoneParent {
            plane,
            zone,
            parent,
            expected,
        } => json!({"kind": "set_zone_parent", "plane": text(plane)?, "zone": text(zone)?,
            "parent": optional(parent.as_deref())?, "expected": hex(expected)}),
        Action::CreateZone {
            plane,
            zone,
            name,
            parent,
            expected,
        } => json!({"kind": "create_zone", "plane": text(plane)?, "zone": text(zone)?,
            "name": optional(name.as_deref())?, "parent": optional(parent.as_deref())?, "expected": hex(expected)}),
        Action::DeleteZone {
            plane,
            zone,
            expected,
        } => {
            json!({"kind": "delete_zone", "plane": text(plane)?, "zone": text(zone)?, "expected": hex(expected)})
        }
        Action::CreateAnchor {
            plane,
            anchor,
            x,
            y,
            expected,
        } => json!({"kind": "create_anchor", "plane": text(plane)?, "anchor": text(anchor)?,
            "x": integer(*x)?, "y": integer(*y)?, "expected": hex(expected)}),
        Action::MoveAnchor {
            plane,
            anchor,
            x,
            y,
            expected,
        } => json!({"kind": "move_anchor", "plane": text(plane)?, "anchor": text(anchor)?,
            "x": integer(*x)?, "y": integer(*y)?, "expected": hex(expected)}),
        Action::DeleteAnchor {
            plane,
            anchor,
            expected,
        } => {
            json!({"kind": "delete_anchor", "plane": text(plane)?, "anchor": text(anchor)?, "expected": hex(expected)})
        }
        Action::SetPortal {
            uid,
            target,
            expected,
        } => {
            let target = match target {
                None => Value::Null,
                Some(PortalTarget::Anchor { plane, anchor }) => {
                    json!({"kind": "anchor", "plane": text(plane)?, "anchor": text(anchor)?})
                }
                Some(PortalTarget::Location { plane, layer, at }) => {
                    json!({"kind": "location", "plane": text(plane)?, "layer": layer,
                        "at": [integer(at[0])?, integer(at[1])?]})
                }
            };
            json!({"kind": "set_portal", "uid": text(uid)?, "target": target, "expected": hex(expected)})
        }
        Action::Reorder { uid, to, expected } => {
            json!({"kind": "reorder", "uid": text(uid)?, "to": to.name(), "expected": hex(expected)})
        }
        Action::SetSubLayer {
            uid,
            sub_layer,
            expected,
        } => {
            json!({"kind": "set_sub_layer", "uid": text(uid)?, "sub_layer": sub_layer, "expected": hex(expected)})
        }
        Action::SetLook {
            uid,
            look,
            expected,
        } => {
            let mut value =
                json!({"kind": "set_look", "uid": text(uid)?, "expected": hex(expected)});
            encode_look(&mut value, look.as_ref())?;
            value
        }
        Action::Select { .. }
        | Action::ClearSelection
        | Action::Undo
        | Action::Redo
        | Action::Reopen => {
            return Err(invalid("only edit actions have a JSON form"));
        }
    };
    Ok(value)
}

/// Writes `look` as the member `mix` or `variant` (ADR 0025), only when
/// given, so an action without one is as before.
fn encode_look(value: &mut Value, look: Option<&VariantChoice>) -> Result<(), ActionError> {
    match look {
        Some(VariantChoice::Mix(id)) => value["mix"] = Value::from(text(id)?),
        Some(VariantChoice::Variant(id)) => value["variant"] = Value::from(text(id)?),
        None => {}
    }
    Ok(())
}

/// Reads the JSON form of an edit action from `value`, as the strict
/// reader `tilewright_jsonc` read it.
///
/// # Errors
/// Refuses, with `action.invalid`, anything but exactly the form
/// [`encode_action`] writes, and, with `action.budget`, a string, stroke
/// or field value over its bound.
#[allow(clippy::too_many_lines)]
pub fn decode_action(value: &jsonc::Value) -> Result<Action, ActionError> {
    let kind = value
        .get("kind")
        .and_then(jsonc::Value::as_str)
        .ok_or_else(|| invalid("an action needs a string kind"))?;
    let members: &[&str] = match kind {
        "move" => &["uid", "x", "y"],
        "set_field" => &["uid", "field", "value"],
        "paint" => &["plane", "layer", "grid", "x", "y", "proto"],
        "paint_stroke" => &["plane", "layer", "grid", "cells", "proto"],
        "fill_terrain" => &["plane", "layer", "grid", "x", "y", "proto", "contiguous"],
        "scatter_terrain" => &["plane", "layer", "grid", "cells", "palette", "seed"],
        "adjust_heights" => &["plane", "layer", "cells", "amount"],
        "flatten_heights" => &["plane", "layer", "cells", "target"],
        "smooth_heights" => &["plane", "layer", "cells", "kernel"],
        "ramp_heights" => &[
            "plane",
            "layer",
            "from",
            "to",
            "radius",
            "from_height",
            "to_height",
        ],
        "cliff_heights" => &[
            "plane", "layer", "from", "to", "radius", "drop", "top", "bottom",
        ],
        "draw_road" => &[
            "plane", "layer", "points", "heights", "style", "radius", "seed",
        ],
        "paint_zones" => &["plane", "layer", "cells", "zone"],
        "remove" | "set_look" => &["uid"],
        "remove_objects" => &["plane", "layer", "cells", "protos"],
        "place" => &["plane", "layer", "x", "y", "proto"],
        "place_objects" => &["plane", "layer", "x", "y", "objects"],
        "scatter_objects" => &[
            "plane", "layer", "cells", "entries", "density", "distance", "ground", "seed",
        ],
        "rename_zone" => &["plane", "zone", "name"],
        "set_zone_parent" => &["plane", "zone", "parent"],
        "create_zone" => &["plane", "zone", "name", "parent"],
        "delete_zone" => &["plane", "zone"],
        "create_anchor" | "move_anchor" => &["plane", "anchor", "x", "y"],
        "delete_anchor" => &["plane", "anchor"],
        "set_portal" => &["uid", "target"],
        "reorder" => &["uid", "to"],
        "set_sub_layer" => &["uid", "sub_layer"],
        _ => return Err(invalid("unknown action kind")),
    };
    // A height edit may also hold `walkable`, a ramp `check_walkable`, a
    // stroke or a fill `by_terrain`, and a road both `check_walkable` and
    // `by_terrain`, each only as `true`; an area removal may hold
    // `skip_layers`, a list of render layers, only when some are skipped; a
    // placement `facing`, and it and a look edit `mix` or `variant`.
    let optional_members: &[&str] = match kind {
        "adjust_heights" | "flatten_heights" | "smooth_heights" => &["walkable"],
        "ramp_heights" => &["check_walkable"],
        "paint_stroke" | "fill_terrain" => &["by_terrain"],
        "draw_road" => &["check_walkable", "by_terrain"],
        "remove_objects" => &["skip_layers"],
        "place" => &["facing", "mix", "variant"],
        "set_look" => &["mix", "variant"],
        _ => &[],
    };
    let present: Vec<&str> = optional_members
        .iter()
        .copied()
        .filter(|name| value.get(name).is_some())
        .collect();
    let mut common = vec!["kind", "expected"];
    common.extend(&present);
    let fields = Fields::of(value, members, &common)?;
    for name in present
        .iter()
        .filter(|name| !matches!(**name, "skip_layers" | "facing" | "mix" | "variant"))
    {
        if !matches!(fields.get(name), jsonc::Value::Bool { value: true, .. }) {
            return Err(invalid(format!(
                "action member {name} is written only as true: leave it out for false"
            )));
        }
    }
    let look = match (present.contains(&"mix"), present.contains(&"variant")) {
        (true, true) => return Err(invalid("an action has mix or variant, not both")),
        (true, false) => Some(VariantChoice::Mix(fields.text("mix")?)),
        (false, true) => Some(VariantChoice::Variant(fields.text("variant")?)),
        (false, false) => None,
    };
    let walkable = present.contains(&"walkable");
    let check_walkable = present.contains(&"check_walkable");
    let by_terrain = present.contains(&"by_terrain");
    let expected = fields.revision("expected")?;
    let action = match kind {
        "move" => Action::Move {
            uid: fields.text("uid")?,
            x: fields.integer("x")?,
            y: fields.integer("y")?,
            expected,
        },
        "set_field" => {
            let value = to_serde(fields.get("value"), 0)?;
            field_value(&value)?;
            Action::SetField {
                uid: fields.text("uid")?,
                field: fields.text("field")?,
                value,
                expected,
            }
        }
        "paint" => Action::Paint {
            plane: fields.text("plane")?,
            layer: fields.layer("layer")?,
            grid: fields.text("grid")?,
            x: fields.integer("x")?,
            y: fields.integer("y")?,
            proto: fields.optional("proto")?,
            expected,
        },
        "paint_stroke" => Action::PaintStroke {
            plane: fields.text("plane")?,
            layer: fields.layer("layer")?,
            grid: fields.text("grid")?,
            cells: fields.cells("cells")?,
            proto: fields.optional("proto")?,
            by_terrain,
            expected,
        },
        "fill_terrain" => Action::FillTerrain {
            plane: fields.text("plane")?,
            layer: fields.layer("layer")?,
            grid: fields.text("grid")?,
            x: fields.integer("x")?,
            y: fields.integer("y")?,
            proto: fields.optional("proto")?,
            contiguous: fields.boolean("contiguous")?,
            by_terrain,
            expected,
        },
        "scatter_terrain" => Action::ScatterTerrain {
            plane: fields.text("plane")?,
            layer: fields.layer("layer")?,
            grid: fields.text("grid")?,
            cells: fields.cells("cells")?,
            palette: fields.text("palette")?,
            seed: fields.seed("seed")?,
            expected,
        },
        "adjust_heights" => Action::AdjustHeights {
            plane: fields.text("plane")?,
            layer: fields.layer("layer")?,
            cells: fields.cells("cells")?,
            amount: height_amount(fields.integer("amount")?)?,
            walkable,
            expected,
        },
        "flatten_heights" => Action::FlattenHeights {
            plane: fields.text("plane")?,
            layer: fields.layer("layer")?,
            cells: fields.cells("cells")?,
            target: height_target(fields.integer("target")?)?,
            walkable,
            expected,
        },
        "smooth_heights" => Action::SmoothHeights {
            plane: fields.text("plane")?,
            layer: fields.layer("layer")?,
            cells: fields.cells("cells")?,
            kernel: smooth_kernel(fields.integer("kernel")?)?,
            walkable,
            expected,
        },
        "ramp_heights" => {
            let plane = fields.text("plane")?;
            let layer = fields.layer("layer")?;
            let ramp = tilewright_editor_ui::ramp::Ramp {
                from: cell(fields.get("from"))?,
                to: cell(fields.get("to"))?,
                radius: ramp_radius(fields.integer("radius")?)?,
                from_height: ramp_height(fields.integer("from_height")?)?,
                to_height: ramp_height(fields.integer("to_height")?)?,
            };
            ramp_points(ramp.from, ramp.to)?;
            Action::RampHeights {
                plane,
                layer,
                from: ramp.from,
                to: ramp.to,
                radius: ramp.radius,
                from_height: ramp.from_height,
                to_height: ramp.to_height,
                check_walkable,
                expected,
            }
        }
        "cliff_heights" => {
            let plane = fields.text("plane")?;
            let layer = fields.layer("layer")?;
            let from = cell(fields.get("from"))?;
            let to = cell(fields.get("to"))?;
            let radius = cliff_radius(fields.integer("radius")?)?;
            let drop = cliff_side(fields.get("drop"))?;
            let top = cliff_height(fields.integer("top")?)?;
            let bottom = cliff_height(fields.integer("bottom")?)?;
            cliff_points(from, to)?;
            cliff_order(top, bottom)?;
            Action::CliffHeights {
                plane,
                layer,
                from,
                to,
                radius,
                drop,
                top,
                bottom,
                expected,
            }
        }
        "draw_road" => {
            let plane = fields.text("plane")?;
            let layer = fields.layer("layer")?;
            let points = fields.points("points")?;
            let heights = fields.road_heights("heights", points.len())?;
            let style = fields.text("style")?;
            let radius = match fields.get("radius") {
                jsonc::Value::Null { .. } => None,
                _ => Some(road_radius(fields.integer("radius")?)?),
            };
            let seed = match fields.get("seed") {
                jsonc::Value::Null { .. } => None,
                _ => Some(fields.seed("seed")?),
            };
            Action::DrawRoad {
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
            }
        }
        "paint_zones" => Action::PaintZones {
            plane: fields.text("plane")?,
            layer: fields.layer("layer")?,
            cells: fields.cells("cells")?,
            zone: fields.optional("zone")?,
            expected,
        },
        "remove" => Action::Remove {
            uid: fields.text("uid")?,
            expected,
        },
        "remove_objects" => Action::RemoveObjects {
            plane: fields.text("plane")?,
            layer: fields.layer("layer")?,
            cells: fields.cells("cells")?,
            protos: fields.filter("protos")?,
            skip_layers: if present.contains(&"skip_layers") {
                Some(fields.skip_layers("skip_layers")?)
            } else {
                None
            },
            expected,
        },
        "place" => Action::Place {
            plane: fields.text("plane")?,
            layer: fields.layer("layer")?,
            x: fields.integer("x")?,
            y: fields.integer("y")?,
            proto: fields.text("proto")?,
            facing: if present.contains(&"facing") {
                Some(fields.text("facing")?)
            } else {
                None
            },
            look,
            expected,
        },
        "place_objects" => Action::PlaceObjects {
            plane: fields.text("plane")?,
            layer: fields.layer("layer")?,
            x: fields.integer("x")?,
            y: fields.integer("y")?,
            objects: fields.objects("objects")?,
            expected,
        },
        "scatter_objects" => {
            let scatter = ObjectScatter {
                entries: fields.entries("entries")?,
                density: fields.small("density")?,
                distance: fields.small("distance")?,
                ground: fields.ground("ground")?,
            };
            scatter_settings(&scatter)?;
            Action::ScatterObjects {
                plane: fields.text("plane")?,
                layer: fields.layer("layer")?,
                cells: fields.cells("cells")?,
                scatter,
                seed: fields.seed("seed")?,
                expected,
            }
        }
        "rename_zone" => Action::RenameZone {
            plane: fields.text("plane")?,
            zone: fields.text("zone")?,
            name: fields.optional("name")?,
            expected,
        },
        "set_zone_parent" => Action::SetZoneParent {
            plane: fields.text("plane")?,
            zone: fields.text("zone")?,
            parent: fields.optional("parent")?,
            expected,
        },
        "create_zone" => Action::CreateZone {
            plane: fields.text("plane")?,
            zone: fields.text("zone")?,
            name: fields.optional("name")?,
            parent: fields.optional("parent")?,
            expected,
        },
        "delete_zone" => Action::DeleteZone {
            plane: fields.text("plane")?,
            zone: fields.text("zone")?,
            expected,
        },
        "create_anchor" => Action::CreateAnchor {
            plane: fields.text("plane")?,
            anchor: fields.text("anchor")?,
            x: fields.integer("x")?,
            y: fields.integer("y")?,
            expected,
        },
        "move_anchor" => Action::MoveAnchor {
            plane: fields.text("plane")?,
            anchor: fields.text("anchor")?,
            x: fields.integer("x")?,
            y: fields.integer("y")?,
            expected,
        },
        "delete_anchor" => Action::DeleteAnchor {
            plane: fields.text("plane")?,
            anchor: fields.text("anchor")?,
            expected,
        },
        "reorder" => Action::Reorder {
            uid: fields.text("uid")?,
            to: stack_move(fields.get("to"))?,
            expected,
        },
        "set_sub_layer" => Action::SetSubLayer {
            uid: fields.text("uid")?,
            sub_layer: sub_layer(fields.integer("sub_layer")?)?,
            expected,
        },
        "set_look" => Action::SetLook {
            uid: fields.text("uid")?,
            look,
            expected,
        },
        _ => Action::SetPortal {
            uid: fields.text("uid")?,
            target: portal_target(fields.get("target"))?,
            expected,
        },
    };
    Ok(action)
}

/// A height edit's form with `"walkable": true` when it keeps the edit
/// walkable; without the member otherwise, so a step recorded before the
/// member existed keeps its exact form and meaning.
fn walkable_member(value: Value, walkable: bool) -> Value {
    true_member(value, "walkable", walkable)
}

/// `value` with member `name` written as `true` when `set`, and without it
/// otherwise: the one form of an optional flag (`walkable`,
/// `check_walkable`, `by_terrain`), so a step recorded before the member
/// existed keeps its exact form and meaning.
fn true_member(mut value: Value, name: &str, set: bool) -> Value {
    if set && let Value::Object(members) = &mut value {
        members.insert(name.into(), Value::Bool(true));
    }
    value
}

fn portal_target(value: &jsonc::Value) -> Result<Option<PortalTarget>, ActionError> {
    if matches!(value, jsonc::Value::Null { .. }) {
        return Ok(None);
    }
    let kind = value
        .get("kind")
        .and_then(jsonc::Value::as_str)
        .ok_or_else(|| invalid("a portal target needs a string kind"))?;
    Ok(Some(match kind {
        "anchor" => {
            let fields = Fields::of(value, &["plane", "anchor"], &["kind"])?;
            PortalTarget::Anchor {
                plane: fields.text("plane")?,
                anchor: fields.text("anchor")?,
            }
        }
        "location" => {
            let fields = Fields::of(value, &["plane", "layer", "at"], &["kind"])?;
            let at = cell(fields.get("at"))?;
            PortalTarget::Location {
                plane: fields.text("plane")?,
                layer: fields.layer("layer")?,
                at,
            }
        }
        _ => return Err(invalid("unknown portal target kind")),
    }))
}

/// The members of one object, checked to be exactly `members` and
/// `common`.
struct Fields<'v> {
    members: &'v [jsonc::Member],
}
impl<'v> Fields<'v> {
    fn of(value: &'v jsonc::Value, members: &[&str], common: &[&str]) -> Result<Self, ActionError> {
        let found = value
            .as_object()
            .ok_or_else(|| invalid("an action is an object"))?;
        // The reader refuses duplicate keys, so equal counts and every
        // member known means exactly these members.
        if found.len() != members.len() + common.len()
            || !found.iter().all(|member| {
                members.contains(&member.key.as_str()) || common.contains(&member.key.as_str())
            })
        {
            return Err(invalid("an action has exactly the members of its kind"));
        }
        Ok(Self { members: found })
    }
    /// [`Self::of`], and the look `value` names with `mix` or `variant`.
    fn with_look(
        value: &'v jsonc::Value,
        members: &[&str],
    ) -> Result<(Self, Option<VariantChoice>), ActionError> {
        let looks: Vec<&str> = ["mix", "variant"]
            .into_iter()
            .filter(|name| value.get(name).is_some())
            .collect();
        let fields = Self::of(value, members, &looks)?;
        let look = match looks.as_slice() {
            [] => None,
            ["mix"] => Some(VariantChoice::Mix(fields.text("mix")?)),
            ["variant"] => Some(VariantChoice::Variant(fields.text("variant")?)),
            _ => return Err(invalid("an object has mix or variant, not both")),
        };
        Ok((fields, look))
    }
    fn get(&self, key: &str) -> &'v jsonc::Value {
        &self
            .members
            .iter()
            .find(|member| member.key == key)
            .expect("members were checked")
            .value
    }
    fn text(&self, key: &str) -> Result<String, ActionError> {
        let value = self
            .get(key)
            .as_str()
            .ok_or_else(|| invalid(format!("action member {key} is a string")))?;
        text(value).map(str::to_owned)
    }
    fn optional(&self, key: &str) -> Result<Option<String>, ActionError> {
        match self.get(key) {
            jsonc::Value::Null { .. } => Ok(None),
            _ => self.text(key).map(Some),
        }
    }
    fn integer(&self, key: &str) -> Result<i64, ActionError> {
        self.get(key)
            .as_i64()
            .ok_or_else(|| invalid(format!("action member {key} is an integer")))
    }
    fn boolean(&self, key: &str) -> Result<bool, ActionError> {
        match self.get(key) {
            jsonc::Value::Bool { value, .. } => Ok(*value),
            _ => Err(invalid(format!("action member {key} is a boolean"))),
        }
    }
    /// A scatter seed: an integer from 0 to 2^32 - 1.
    fn seed(&self, key: &str) -> Result<u32, ActionError> {
        u32::try_from(self.integer(key)?)
            .map_err(|_| invalid(format!("action member {key} is outside the seed range")))
    }
    fn layer(&self, key: &str) -> Result<i32, ActionError> {
        i32::try_from(self.integer(key)?)
            .map_err(|_| invalid(format!("action member {key} is outside the layer range")))
    }
    fn revision(&self, key: &str) -> Result<[u8; 32], ActionError> {
        self.get(key)
            .as_str()
            .and_then(unhex)
            .ok_or_else(|| invalid(format!("action member {key} is a revision")))
    }
    /// A stamp's members: 1 to [`limits::STAMP_OBJECTS`] objects of `proto`
    /// and `offset`, and `mix` or `variant` when one names a look, each
    /// offset at most [`limits::STAMP_OFFSET`] either way, the engine's rule.
    fn objects(&self, key: &str) -> Result<Vec<StampObject>, ActionError> {
        let items = self
            .get(key)
            .as_array()
            .ok_or_else(|| invalid(format!("action member {key} is an array of objects")))?;
        if items.len() > limits::STAMP_OBJECTS {
            return Err(budget("a stamp has too many objects"));
        }
        let objects = items
            .iter()
            .map(|item| {
                let (fields, look) = Fields::with_look(item, &["proto", "offset"])?;
                Ok(StampObject {
                    proto: fields.text("proto")?,
                    offset: cell(fields.get("offset"))?,
                    look,
                })
            })
            .collect::<Result<Vec<_>, ActionError>>()?;
        stamp_objects(&objects)?;
        Ok(objects)
    }
    /// A `scatter_objects`'s entries: `proto` and `weight`, and `mix` or
    /// `variant` when the entry names a look.
    fn entries(&self, key: &str) -> Result<Vec<ScatterEntry>, ActionError> {
        let items = self
            .get(key)
            .as_array()
            .ok_or_else(|| invalid(format!("action member {key} is an array of entries")))?;
        if items.len() > limits::SCATTER_ENTRIES {
            return Err(budget("an object scatter has too many entries"));
        }
        items
            .iter()
            .map(|item| {
                let (fields, look) = Fields::with_look(item, &["proto", "weight"])?;
                Ok(ScatterEntry {
                    proto: fields.text("proto")?,
                    look,
                    weight: u32::try_from(fields.integer("weight")?)
                        .map_err(|_| invalid("an entry's weight is from 1 to 10000"))?,
                })
            })
            .collect()
    }
    /// A small whole number; the engine's rule bounds it further.
    fn small(&self, key: &str) -> Result<u16, ActionError> {
        u16::try_from(self.integer(key)?)
            .map_err(|_| invalid(format!("action member {key} is outside its range")))
    }
    /// The ground of a `scatter_objects`: `null`, or `grid` and `values`.
    fn ground(&self, key: &str) -> Result<Option<ScatterGround>, ActionError> {
        let value = self.get(key);
        if matches!(value, jsonc::Value::Null { .. }) {
            return Ok(None);
        }
        let fields = Fields::of(value, &["grid", "values"], &[])?;
        let items = fields
            .get("values")
            .as_array()
            .ok_or_else(|| invalid("a scatter's ground values are an array"))?;
        if items.len() > limits::SCATTER_GROUND {
            return Err(budget("a scatter names too many ground values"));
        }
        let values = items
            .iter()
            .map(|item| {
                item.as_str()
                    .ok_or_else(|| invalid("a scatter's ground values are strings"))
                    .and_then(text)
                    .map(str::to_owned)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(ScatterGround {
            grid: fields.text("grid")?,
            values,
        }))
    }
    /// An object filter: `null`, or an array of 1 to
    /// [`limits::FILTER_PROTOS`] prototype strings, distinct and in
    /// increasing order, the engine's rule.
    fn filter(&self, key: &str) -> Result<Option<Vec<String>>, ActionError> {
        let value = self.get(key);
        if matches!(value, jsonc::Value::Null { .. }) {
            return Ok(None);
        }
        let items = value.as_array().ok_or_else(|| {
            invalid(format!(
                "action member {key} is an array of prototypes or null"
            ))
        })?;
        filter_count(items.len())?;
        let protos = items
            .iter()
            .map(|item| {
                item.as_str()
                    .ok_or_else(|| invalid("an object filter's prototypes are strings"))
                    .and_then(text)
                    .map(str::to_owned)
            })
            .collect::<Result<Vec<_>, _>>()?;
        filter_order(&protos)?;
        Ok(Some(protos))
    }
    /// Skipped render layers: an array of 1 to [`limits::SKIP_LAYERS`]
    /// strings, distinct and in increasing order, the engine's rule; the
    /// engine checks that each is a render layer. Written only when some
    /// layers are skipped.
    fn skip_layers(&self, key: &str) -> Result<Vec<String>, ActionError> {
        let items = self
            .get(key)
            .as_array()
            .ok_or_else(|| invalid(format!("action member {key} is an array of render layers")))?;
        // As for `protos`: the count, then each string, then the order.
        skip_count(items.len())?;
        let layers = items
            .iter()
            .map(|item| {
                item.as_str()
                    .ok_or_else(|| invalid("skipped layers are strings"))
                    .and_then(text)
                    .map(str::to_owned)
            })
            .collect::<Result<Vec<_>, _>>()?;
        skip_order(&layers)?;
        Ok(layers)
    }
    /// A road's points: 2 to [`limits::ROAD_POINTS`] cells within the
    /// World integer range, no cell twice in a row, consecutive cells at
    /// most [`limits::RAMP_STEPS`] apart along x and along y, the engine's
    /// rule.
    fn points(&self, key: &str) -> Result<Vec<[i64; 2]>, ActionError> {
        let items = self
            .get(key)
            .as_array()
            .ok_or_else(|| invalid(format!("action member {key} is an array of cells")))?;
        if items.len() > limits::ROAD_POINTS {
            return Err(budget("a road has too many points"));
        }
        let points = items.iter().map(cell).collect::<Result<Vec<_>, _>>()?;
        road_points(&points)?;
        Ok(points)
    }
    /// A road's heights: `null`, or one integer per point, each at most
    /// [`limits::ROAD_HEIGHT`] either way, the engine's rule. Whether the
    /// style needs them, and the catalog's range holds them, is the
    /// engine's question.
    fn road_heights(&self, key: &str, points: usize) -> Result<Option<Vec<i32>>, ActionError> {
        let value = self.get(key);
        if matches!(value, jsonc::Value::Null { .. }) {
            return Ok(None);
        }
        let items = value.as_array().ok_or_else(|| {
            invalid(format!(
                "action member {key} is an array of integers or null"
            ))
        })?;
        if items.len() != points {
            return Err(invalid("a road records one height per point"));
        }
        items
            .iter()
            .map(|item| {
                item.as_i64()
                    .ok_or_else(|| invalid("a road height is an integer from -1024 to 1024"))
                    .and_then(road_height)
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }
    fn cells(&self, key: &str) -> Result<Vec<[i64; 2]>, ActionError> {
        let items = self
            .get(key)
            .as_array()
            .ok_or_else(|| invalid(format!("action member {key} is an array of cells")))?;
        let cells = items.iter().map(cell).collect::<Result<Vec<_>, _>>()?;
        stroke_cells(&cells)?;
        Ok(cells)
    }
}

fn cell(value: &jsonc::Value) -> Result<[i64; 2], ActionError> {
    match value.as_array() {
        Some([x, y]) => match (x.as_i64(), y.as_i64()) {
            (Some(x), Some(y)) => Ok([x, y]),
            _ => Err(invalid("a cell is two integers")),
        },
        _ => Err(invalid("a cell is two integers")),
    }
}

fn text(value: &str) -> Result<&str, ActionError> {
    if value.len() > limits::TEXT_BYTES {
        return Err(budget("an action string is too long"));
    }
    no_nul(value)?;
    Ok(value)
}
/// The strict reader refuses NUL in strings, escaped or not, as World does.
fn no_nul(value: &str) -> Result<(), ActionError> {
    if value.contains('\0') {
        return Err(invalid("a string holds NUL"));
    }
    Ok(())
}
fn optional(value: Option<&str>) -> Result<Value, ActionError> {
    Ok(value
        .map(text)
        .transpose()?
        .map_or(Value::Null, Value::from))
}
fn integer(value: i64) -> Result<i64, ActionError> {
    if value.unsigned_abs() > limits::INTEGER.unsigned_abs() {
        return Err(invalid("a coordinate is outside the World integer range"));
    }
    Ok(value)
}
/// A height adjustment's amount: an integer, not 0, at most
/// [`limits::HEIGHT_AMOUNT`] either way, the engine's rule.
fn height_amount(amount: i64) -> Result<i32, ActionError> {
    i32::try_from(amount)
        .ok()
        .filter(|amount| tilewright_editor_ui::sculpt::check_amount(*amount).is_ok())
        .ok_or_else(|| invalid("a height amount is an integer from -1024 to 1024, not 0"))
}
/// A flatten's target height: an integer at most
/// [`limits::HEIGHT_TARGET`] either way, the engine's rule. Whether the
/// catalog's range holds it is the engine's question when the step is
/// prepared, not the reader's.
fn height_target(target: i64) -> Result<i32, ActionError> {
    i32::try_from(target)
        .ok()
        .filter(|target| tilewright_editor_ui::sculpt::check_target(*target).is_ok())
        .ok_or_else(|| invalid("a flatten target is an integer from -1024 to 1024"))
}
/// A ramp's corridor radius: an integer from 0 to
/// [`limits::RAMP_RADIUS`], the engine's rule.
fn ramp_radius(radius: i64) -> Result<u16, ActionError> {
    u16::try_from(radius)
        .ok()
        .filter(|radius| tilewright_editor_ui::corridor::check_radius(*radius).is_ok())
        .ok_or_else(|| {
            invalid(format!(
                "a ramp radius is an integer from 0 to {}",
                limits::RAMP_RADIUS
            ))
        })
}
/// The engine's rule for a ramp's points (part of
/// [`tilewright_editor_ui::ramp::check`]): two different cells at most
/// [`limits::RAMP_STEPS`] steps apart. One point twice is not a ramp the
/// engine could record, nor are two further apart than any view holds.
fn ramp_points(from: [i64; 2], to: [i64; 2]) -> Result<(), ActionError> {
    if from == to {
        return Err(invalid("a ramp's from and to are two different cells"));
    }
    if tilewright_editor_ui::corridor::steps(from, to) > u128::from(limits::RAMP_STEPS) {
        return Err(invalid(format!(
            "a ramp's from and to are at most {} cells apart along x and along y",
            limits::RAMP_STEPS
        )));
    }
    Ok(())
}
/// A ramp's end height: an integer at most [`limits::RAMP_HEIGHT`] either
/// way, the engine's rule. Whether the catalog's range holds it is the
/// engine's question, as for a flatten's target.
fn ramp_height(height: i64) -> Result<i32, ActionError> {
    i32::try_from(height)
        .ok()
        .filter(|height| tilewright_editor_ui::ramp::check_height(*height).is_ok())
        .ok_or_else(|| invalid("a ramp end height is an integer from -1024 to 1024"))
}
/// A cliff's corridor radius: an integer from 1 to
/// [`limits::RAMP_RADIUS`], the engine's rule (radius 0 draws no shelf).
fn cliff_radius(radius: i64) -> Result<u16, ActionError> {
    u16::try_from(radius)
        .ok()
        .filter(|radius| {
            *radius >= 1 && tilewright_editor_ui::corridor::check_radius(*radius).is_ok()
        })
        .ok_or_else(|| {
            invalid(format!(
                "a cliff radius is an integer from 1 to {}",
                limits::RAMP_RADIUS
            ))
        })
}
/// A cliff's `drop`: the string `"left"` or `"right"`
/// ([`tilewright_editor_ui::cliff::Side`]).
fn cliff_side(value: &jsonc::Value) -> Result<tilewright_editor_ui::cliff::Side, ActionError> {
    value
        .as_str()
        .and_then(tilewright_editor_ui::cliff::Side::named)
        .ok_or_else(|| invalid("a cliff drop is \"left\" or \"right\""))
}
/// A `reorder`'s `to`.
fn stack_move(value: &jsonc::Value) -> Result<StackMove, ActionError> {
    value
        .as_str()
        .and_then(StackMove::named)
        .ok_or_else(|| invalid("a reorder goes to \"up\", \"down\", \"top\" or \"bottom\""))
}
/// A `sub_layer`: the World format's signed 16-bit integer.
fn sub_layer(value: i64) -> Result<i16, ActionError> {
    i16::try_from(value).map_err(|_| invalid("a sub-layer is an integer from -32768 to 32767"))
}
/// A cliff's `top` or `bottom`: an integer at most
/// [`limits::CLIFF_HEIGHT`] either way, the engine's rule. Whether the
/// catalog's range holds it is the engine's question.
fn cliff_height(height: i64) -> Result<i32, ActionError> {
    i32::try_from(height)
        .ok()
        .filter(|height| tilewright_editor_ui::cliff::check_height(*height).is_ok())
        .ok_or_else(|| invalid("a cliff top or bottom is an integer from -1024 to 1024"))
}
/// The engine's rule for a cliff's points (part of
/// [`tilewright_editor_ui::cliff::check`]): two different cells at most
/// [`limits::RAMP_STEPS`] steps apart.
fn cliff_points(from: [i64; 2], to: [i64; 2]) -> Result<(), ActionError> {
    if from == to {
        return Err(invalid("a cliff's from and to are two different cells"));
    }
    if tilewright_editor_ui::corridor::steps(from, to) > u128::from(limits::RAMP_STEPS) {
        return Err(invalid(format!(
            "a cliff's from and to are at most {} cells apart along x and along y",
            limits::RAMP_STEPS
        )));
    }
    Ok(())
}
/// The engine's rule for a cliff's heights: `top` above `bottom`. A cliff
/// whose top is not above its bottom is not one the engine could record.
fn cliff_order(top: i32, bottom: i32) -> Result<(), ActionError> {
    if top <= bottom {
        return Err(invalid(format!(
            "a cliff's top is above its bottom: top {top} is not above bottom {bottom}"
        )));
    }
    Ok(())
}
/// A road's `radius` when it records one: an integer from 0 to
/// [`limits::RAMP_RADIUS`], the engine's rule.
fn road_radius(radius: i64) -> Result<u16, ActionError> {
    u16::try_from(radius)
        .ok()
        .filter(|radius| tilewright_editor_ui::corridor::check_radius(*radius).is_ok())
        .ok_or_else(|| {
            invalid(format!(
                "a road radius is null or an integer from 0 to {}",
                limits::RAMP_RADIUS
            ))
        })
}
/// A road's height at a point: an integer at most [`limits::ROAD_HEIGHT`]
/// either way, the engine's rule.
fn road_height(height: i64) -> Result<i32, ActionError> {
    i32::try_from(height)
        .ok()
        .filter(|height| height.unsigned_abs() <= limits::ROAD_HEIGHT.unsigned_abs())
        .ok_or_else(|| invalid("a road height is an integer from -1024 to 1024"))
}
/// The engine's rule for a road's points (part of
/// [`tilewright_editor_ui::draw_road::check`]): at least two (more than
/// [`limits::ROAD_POINTS`] is over a bound, checked first), no cell twice
/// in a row, consecutive cells at most [`limits::RAMP_STEPS`] apart, and
/// at most [`limits::ROAD_LINE_TILES`] tiles of line in all (over a bound).
fn road_points(points: &[[i64; 2]]) -> Result<(), ActionError> {
    if points.len() > limits::ROAD_POINTS {
        return Err(budget("a road has too many points"));
    }
    if points.len() < 2 {
        return Err(invalid("a road has at least two points"));
    }
    let mut tiles = 1u128;
    for pair in points.windows(2) {
        if pair[0] == pair[1] {
            return Err(invalid("a road never has the same point twice in a row"));
        }
        let steps = tilewright_editor_ui::corridor::steps(pair[0], pair[1]);
        if steps > u128::from(limits::RAMP_STEPS) {
            return Err(invalid(format!(
                "a road's consecutive points are at most {} cells apart along x and along y",
                limits::RAMP_STEPS
            )));
        }
        tiles += steps;
    }
    if tiles > limits::ROAD_LINE_TILES {
        return Err(budget(format!(
            "a road's line covers {tiles} tiles over all its segments, more than {}",
            limits::ROAD_LINE_TILES
        )));
    }
    Ok(())
}
/// A road's points as written: [`road_points`]'s rule, each coordinate
/// within the World integer range.
fn encode_points(points: &[[i64; 2]]) -> Result<Vec<Value>, ActionError> {
    road_points(points)?;
    points
        .iter()
        .map(|&[x, y]| Ok(json!([integer(x)?, integer(y)?])))
        .collect()
}
/// A road's heights as written: `null`, or one per point (`points` of
/// them), each within [`limits::ROAD_HEIGHT`].
fn encode_road_heights(heights: Option<&[i32]>, points: usize) -> Result<Value, ActionError> {
    let Some(heights) = heights else {
        return Ok(Value::Null);
    };
    if heights.len() != points {
        return Err(invalid("a road records one height per point"));
    }
    heights
        .iter()
        .map(|&height| road_height(i64::from(height)).map(Value::from))
        .collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
}
/// A smooth's kernel version: [`limits::SMOOTH_KERNEL`], the only one this
/// editor knows. Another version is a rule this editor cannot apply or
/// show, so an action holding one is refused, as an unknown action kind
/// is.
fn smooth_kernel(kernel: i64) -> Result<u32, ActionError> {
    u32::try_from(kernel)
        .ok()
        .filter(|kernel| tilewright_editor_ui::sculpt::check_kernel(*kernel).is_ok())
        .ok_or_else(|| {
            invalid(format!(
                "unknown smooth kernel; this editor knows kernel {}",
                limits::SMOOTH_KERNEL
            ))
        })
}

/// The engine's rule for a stroke's cells (`stroke_cells` in the ui
/// crate's session): at least one, at most [`limits::CELLS`], distinct
/// and in increasing order.
fn stroke_cells(cells: &[[i64; 2]]) -> Result<(), ActionError> {
    if cells.len() > limits::CELLS {
        return Err(budget("a stroke has too many cells"));
    }
    if cells.is_empty() {
        return Err(invalid("a stroke has at least one cell"));
    }
    if !cells.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(invalid(
            "a stroke's cells are distinct and in increasing order",
        ));
    }
    Ok(())
}
/// The engine's rule for a stamp's members
/// ([`tilewright_editor_ui::stamp::check_objects`]): 1 to
/// [`limits::STAMP_OBJECTS`], each offset at most [`limits::STAMP_OFFSET`]
/// either way. Too many is over a bound; none, or an offset past it, is not
/// a stamp the engine could record.
fn stamp_objects(objects: &[StampObject]) -> Result<(), ActionError> {
    if objects.len() > limits::STAMP_OBJECTS {
        return Err(budget("a stamp has too many objects"));
    }
    if objects.is_empty() {
        return Err(invalid("a stamp has at least one object"));
    }
    if !objects
        .iter()
        .all(|object| tilewright_editor_ui::stamp::offset_in_bounds(object.offset))
    {
        return Err(invalid(
            "a stamp object's offset is an integer from -4095 to 4095 on each axis",
        ));
    }
    Ok(())
}
fn encode_objects(objects: &[StampObject]) -> Result<Value, ActionError> {
    stamp_objects(objects)?;
    objects
        .iter()
        .map(|object| {
            let mut value = json!({"proto": text(&object.proto)?,
                "offset": [object.offset[0], object.offset[1]]});
            encode_look(&mut value, object.look.as_ref())?;
            Ok(value)
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
}
/// The engine's rule for a scatter's settings
/// ([`tilewright_editor_ui::scatter_objects::check`]): too many entries or
/// ground values are over a bound; anything else it refuses is not a
/// scatter the engine could record.
fn scatter_settings(scatter: &ObjectScatter) -> Result<(), ActionError> {
    tilewright_editor_ui::scatter_objects::check(scatter).map_err(|error| {
        if error.code() == RefusalCode::InputBudget {
            budget(error.message())
        } else {
            invalid(error.message())
        }
    })
}
fn encode_entries(entries: &[ScatterEntry]) -> Result<Value, ActionError> {
    entries
        .iter()
        .map(|entry| {
            let mut value = json!({"proto": text(&entry.proto)?, "weight": entry.weight});
            encode_look(&mut value, entry.look.as_ref())?;
            Ok(value)
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
}
fn encode_ground(ground: Option<&ScatterGround>) -> Result<Value, ActionError> {
    let Some(ground) = ground else {
        return Ok(Value::Null);
    };
    let values = ground
        .values
        .iter()
        .map(|value| text(value))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"grid": text(&ground.grid)?, "values": values}))
}
/// The engine's rule for an object filter's size
/// ([`tilewright_editor_ui::remove_objects::check_filter`]): 1 to
/// [`limits::FILTER_PROTOS`] prototypes. Too many is over a bound; none is
/// not a filter (`null` is every granted prototype).
fn filter_count(count: usize) -> Result<(), ActionError> {
    if count > limits::FILTER_PROTOS {
        return Err(budget(format!(
            "an object filter names at most {} prototypes",
            limits::FILTER_PROTOS
        )));
    }
    if count == 0 {
        return Err(invalid(
            "an object filter names at least one prototype; null is every granted prototype",
        ));
    }
    Ok(())
}
/// The engine's rule for an object filter's order: distinct and in
/// increasing order.
fn filter_order(protos: &[String]) -> Result<(), ActionError> {
    if !protos.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(invalid(
            "an object filter's prototypes are distinct and in increasing order",
        ));
    }
    Ok(())
}
/// The engine's bound on skipped layers: 1 to [`limits::SKIP_LAYERS`].
/// Too many is over a bound; none has no form.
fn skip_count(count: usize) -> Result<(), ActionError> {
    if count > limits::SKIP_LAYERS {
        return Err(budget(format!(
            "skipped layers name at most {} render layers",
            limits::SKIP_LAYERS
        )));
    }
    if count == 0 {
        return Err(invalid(
            "skipped layers name at least one render layer; leave the member out for none",
        ));
    }
    Ok(())
}
/// The engine's rule for skipped layers' order: distinct and increasing.
fn skip_order(layers: &[String]) -> Result<(), ActionError> {
    if !layers.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(invalid(
            "skipped layers are distinct and in increasing order",
        ));
    }
    Ok(())
}
/// Skipped layers as written, checked as the reader checks them: the
/// count, then each string, then the order.
fn encode_skip_layers(layers: &[String]) -> Result<Value, ActionError> {
    skip_count(layers.len())?;
    let items = layers
        .iter()
        .map(|layer| text(layer).map(Value::from))
        .collect::<Result<Vec<_>, _>>()?;
    skip_order(layers)?;
    Ok(Value::Array(items))
}
fn encode_filter(protos: Option<&[String]>) -> Result<Value, ActionError> {
    let Some(protos) = protos else {
        return Ok(Value::Null);
    };
    filter_count(protos.len())?;
    let items = protos
        .iter()
        .map(|proto| text(proto).map(Value::from))
        .collect::<Result<Vec<_>, _>>()?;
    filter_order(protos)?;
    Ok(Value::Array(items))
}
fn encode_cells(cells: &[[i64; 2]]) -> Result<Value, ActionError> {
    stroke_cells(cells)?;
    cells
        .iter()
        .map(|&[x, y]| Ok(json!([integer(x)?, integer(y)?])))
        .collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
}

/// A field value within the engine's budget and the World format's
/// numbers: at most [`limits::FIELD_VALUE_DEPTH`] levels of nesting,
/// [`limits::FIELD_VALUE_ENTRIES`] values and
/// [`limits::FIELD_VALUE_BYTES`] encoded, every integer within
/// [`limits::INTEGER`].
fn field_value(value: &Value) -> Result<(), ActionError> {
    fn walk(value: &Value, depth: usize) -> Result<(), ActionError> {
        if depth > limits::FIELD_VALUE_DEPTH {
            return Err(budget("a field value is nested too deeply"));
        }
        match value {
            Value::Number(number) if !number.is_f64() => {
                if number.as_i64().is_none_or(|n| integer(n).is_err()) {
                    return Err(invalid(
                        "a field value integer is outside the World integer range",
                    ));
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, depth + 1)?;
                }
            }
            Value::Object(members) => {
                if members.len() > limits::OBJECT_KEYS {
                    return Err(budget("a field value object has too many members"));
                }
                for (key, member) in members {
                    no_nul(key)?;
                    walk(member, depth + 1)?;
                }
            }
            Value::String(text) => no_nul(text)?,
            _ => {}
        }
        Ok(())
    }
    walk(value, 0)?;
    if entries(value) > limits::FIELD_VALUE_ENTRIES {
        return Err(budget("a field value holds too many entries"));
    }
    if value.to_string().len() > limits::FIELD_VALUE_BYTES {
        return Err(budget("a field value is too large"));
    }
    Ok(())
}

/// How many values `value` holds, itself included, as the engine counts.
fn entries(value: &Value) -> usize {
    1 + match value {
        Value::Array(items) => items.iter().map(entries).sum(),
        Value::Object(members) => members.values().map(entries).sum(),
        _ => 0,
    }
}

/// The serde form of a JSON value read by the strict reader. Depth is
/// bounded by the reader's own limit and checked again by
/// [`field_value`].
fn to_serde(value: &jsonc::Value, depth: usize) -> Result<Value, ActionError> {
    if depth > limits::FIELD_VALUE_DEPTH {
        return Err(budget("a field value is nested too deeply"));
    }
    Ok(match value {
        jsonc::Value::Null { .. } => Value::Null,
        jsonc::Value::Bool { value, .. } => Value::Bool(*value),
        jsonc::Value::Integer { value, .. } => Value::from(*value),
        jsonc::Value::Float { value, .. } => Number::from_f64(*value)
            .map(Value::Number)
            .ok_or_else(|| invalid("a field value number is not finite"))?,
        jsonc::Value::String { value, .. } => Value::String(value.clone()),
        jsonc::Value::Array { items, .. } => Value::Array(
            items
                .iter()
                .map(|item| to_serde(item, depth + 1))
                .collect::<Result<_, _>>()?,
        ),
        jsonc::Value::Object { members, .. } => {
            let mut map = Map::new();
            for member in members {
                map.insert(member.key.clone(), to_serde(&member.value, depth + 1)?);
            }
            Value::Object(map)
        }
    })
}
