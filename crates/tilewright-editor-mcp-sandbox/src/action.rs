// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The `edit` tool's `action`: the Action JSON form (`docs/SANDBOX.md`)
//! as a JSON Schema, and the one rewrite the server makes before the
//! sandbox crate's decoder, which stays the authority on what an action
//! is.

use std::fmt::Write as _;
use tilewright_editor_sandbox::limits;
use tilewright_jsonc::Value;

/// Every action kind and its members besides `kind` and `expected`, in
/// the decoder's order. Each member's schema is [`member`]'s.
pub const KINDS: [(&str, &[&str]); 29] = [
    ("move", &["uid", "x", "y"]),
    ("set_field", &["uid", "field", "value"]),
    ("paint", &["plane", "layer", "grid", "x", "y", "proto"]),
    (
        "paint_stroke",
        &["plane", "layer", "grid", "cells", "proto"],
    ),
    (
        "fill_terrain",
        &["plane", "layer", "grid", "x", "y", "proto", "contiguous"],
    ),
    (
        "scatter_terrain",
        &["plane", "layer", "grid", "cells", "palette", "seed"],
    ),
    ("adjust_heights", &["plane", "layer", "cells", "amount"]),
    ("flatten_heights", &["plane", "layer", "cells", "target"]),
    ("smooth_heights", &["plane", "layer", "cells", "kernel"]),
    (
        "ramp_heights",
        &[
            "plane",
            "layer",
            "from",
            "to",
            "radius",
            "from_height",
            "to_height",
        ],
    ),
    (
        "cliff_heights",
        &[
            "plane", "layer", "from", "to", "radius", "drop", "top", "bottom",
        ],
    ),
    (
        "draw_road",
        &[
            "plane", "layer", "points", "heights", "style", "radius", "seed",
        ],
    ),
    ("paint_zones", &["plane", "layer", "cells", "zone"]),
    ("remove", &["uid"]),
    ("remove_objects", &["plane", "layer", "cells", "protos"]),
    ("place", &["plane", "layer", "x", "y", "proto"]),
    ("place_objects", &["plane", "layer", "x", "y", "objects"]),
    (
        "scatter_objects",
        &[
            "plane", "layer", "cells", "entries", "density", "distance", "ground", "seed",
        ],
    ),
    ("rename_zone", &["plane", "zone", "name"]),
    ("set_zone_parent", &["plane", "zone", "parent"]),
    ("create_zone", &["plane", "zone", "name", "parent"]),
    ("delete_zone", &["plane", "zone"]),
    ("create_anchor", &["plane", "anchor", "x", "y"]),
    ("move_anchor", &["plane", "anchor", "x", "y"]),
    ("delete_anchor", &["plane", "anchor"]),
    ("set_portal", &["uid", "target"]),
    ("reorder", &["uid", "to"]),
    ("set_sub_layer", &["uid", "sub_layer"]),
    ("set_look", &["uid"]),
];

/// The action kinds that may also hold `mix` or `variant`: an object's look
/// (ADR 0025).
pub const LOOK_KINDS: [&str; 2] = ["place", "set_look"];

/// The action kinds that may also hold `walkable`, which is optional:
/// the height edits.
pub const WALKABLE_KINDS: [&str; 3] = ["adjust_heights", "flatten_heights", "smooth_heights"];

/// The schema of a height edit's optional `walkable`.
const WALKABLE: &str = r#"{"type":"boolean","default":false,"description":"Keep the edit walkable: after the action's own rule, each changed cell is clamped so that every side step it makes with the tiles around it, within the catalog's active view, is at most the World profile's movement.max_step either way (the overview tool reports movement). A cell is clamped into [h(u) - max_step * d, h(u) + max_step * d] for every tile u the edit leaves at its height, d the number of side steps from it to u through cells the edit changes, kept in the granted range, and kept between its height before and the action's new height (an edit is reduced, never reversed); a cell that cannot meet every bound (first those at a cliff's edge), or still steps more than max_step to a changed neighbour, is held at its height, and the bounds are worked out again. Cells the clamp leaves at their height are left out. Refused when the profile has no movement. Omit it, or false, for the rule alone."}"#;

/// The action kinds that may also hold `check_walkable`, which is
/// optional: the ramp and the road.
pub const CHECK_WALKABLE_KINDS: [&str; 2] = ["ramp_heights", "draw_road"];

/// The schema of a ramp's optional `check_walkable`.
const CHECK_WALKABLE: &str = r#"{"type":"boolean","default":false,"description":"Check that the ramp can be walked: every side edge between two of the ramp's cells must rise at most the World profile's movement.max_step (the overview tool reports movement), or the whole ramp is refused with target.unsupported, naming the steepest edge, its rise and how far apart the ends would need to be. The heights are never changed to pass: there is no clamp. Edges from a ramp cell to a tile outside the ramp (its side walls) are not checked. Also refused when the ramp's tiles are not joined through side neighbours, which is the case for radius 0 on a line that is not straight along x or y (it steps diagonally at least once, and a side step cannot cross such a hop, so the rise across it cannot be checked): use a radius of at least 1. Refused when the profile has no movement. Omit it, or false, for the rule alone."}"#;

/// The schema of a road's optional `check_walkable`.
const ROAD_CHECK_WALKABLE: &str = r#"{"type":"boolean","default":false,"description":"Check that the road's graded centre can be walked: every side edge between two graded tiles must rise at most the World profile's movement.max_step (the overview tool reports movement) after the road, or the whole road is refused with target.unsupported, naming the steepest edge and its rise. The heights are never changed to pass: there is no clamp. Edges from a graded tile to any other tile (the bank, the ground beside the road, the tiles past the first and last points) are side walls and are not checked. Also refused when the graded tiles are not joined through side neighbours, as radius 0 off a straight x or y line is: use a radius of at least 1. Refused for a style without heights, and when the profile has no movement. Omit it, or false, for the rule alone."}"#;

/// The action kinds that may also hold `by_terrain`, which is optional:
/// the brush stroke, the fill and the road.
pub const BY_TERRAIN_KINDS: [&str; 3] = ["paint_stroke", "fill_terrain", "draw_road"];

/// The schema of a road's optional `by_terrain`.
const ROAD_BY_TERRAIN: &str = r#"{"type":"boolean","default":false,"description":"Paint by terrain, as paint_stroke's by_terrain does, cell by cell: where the value the road paints into a tile (the style's value, or the value its palette draws for the tile) is a terrain's first proto, a tile whose value is already of that terrain is left out, so its variant survives. On the terrain layer of the World profile's terrain transitions only: refused with input.invalid when the profile has no transitions or the style's grid is not their terrain layer. Omit it, or false, to paint every tile that does not hold its value."}"#;

/// The schema of a stroke's or fill's optional `by_terrain`.
const BY_TERRAIN: &str = r#"{"type":"boolean","default":false,"description":"Match by terrain rather than by raw value, on the terrain layer of the World profile's terrain transitions (a value's terrain is the terrain whose protos hold it; the catalog tool's terrain_palette names each value's terrain and marks variants). paint_stroke: when proto is a terrain's first proto, cells whose value is already of that terrain are left out, so their variants survive; when proto is a variant, a value in no terrain, or null, it changes nothing, so a variant is still placed and an erase erases every covered cell. fill_terrain: when the start cell's value belongs to a terrain, the region is the cells whose value belongs to that terrain, variants included; when it belongs to none (no terrain, or a value in no terrain), the start cell's raw value is matched as without the member. Then, as for paint_stroke, when proto is a terrain's first proto the region's cells already of that terrain are left out, so filling a terrain's region with its own first proto changes nothing (change.none); with a variant, a value in no terrain, or null nothing more is left out than without the member, so null erases the whole region, variants included. Refused with input.invalid when the profile has no transitions or grid is not their terrain layer. Omit it, or false, to match raw values."}"#;

/// The schema of a `remove_objects`'s optional `skip_layers`.
fn skip_layers() -> String {
    format!(
        r#"{{"type":"array","items":{0},"minItems":1,"maxItems":{1},"uniqueItems":true,"description":"Render layers of the World profile (the overview tool lists them as profile.render_layers) whose objects stay: 1 to {1} layers, distinct and in increasing byte order. Granted objects the filter holds on one of them are left where they are, and a note counts them; the desktop editor names the layers it hides here, so a recorded removal says exactly what it removes. A name that is not a render layer is refused with target.unknown. Omit it to skip no layer."}}"#,
        text(),
        limits::SKIP_LAYERS
    )
}

/// The schema of a `place`'s optional `facing` (ADR 0022).
fn facing() -> String {
    format!(
        r#"{{"allOf":[{}],"description":"The new object's facing: a value the prototype's catalog facing member offers (the catalog tool's prototypes list each member), written to the member's field in the same insert in place of any default. Refused with input.invalid when the prototype has no facing member or the member does not offer the value. Omit it to write the grant's defaults only."}}"#,
        text()
    )
}

/// The schema of the optional member `name`, `mix` or `variant`, of a
/// `place` or a `set_look` (ADR 0025).
fn look(kind: &str, name: &str) -> String {
    let what = if name == "mix" {
        "The mix the object's look is picked from: a mix of its prototype. World picks one of the mix's variants from the object's tile, so the look can change when the object moves."
    } else {
        "The look the object always has: a variant of its prototype."
    };
    let without = if kind == "place" {
        "Omit both and the prototype's mix default picks, when it has variants."
    } else {
        "Omit both to remove what the object says: its prototype's mix default then picks. The object's prototype must have variants and be granted by the catalog's editing.objects (grant.missing). A look the object already has is refused with change.none."
    };
    format!(
        r#"{{"allOf":[{}],"description":"{what} Not together with the other one of mix and variant. The catalog tool's prototypes list both under world_variants. Refused with input.invalid when the prototype does not have it. {without}"}}"#,
        text()
    )
}

/// A string of an action: at most [`limits::TEXT_BYTES`] bytes (the
/// schema can only count characters) and no NUL.
fn text() -> String {
    format!(
        r#"{{"type":"string","maxLength":{},"pattern":"^[^\\u0000]*$"}}"#,
        limits::TEXT_BYTES
    )
}

fn optional_text() -> String {
    format!(r#"{{"anyOf":[{},{{"type":"null"}}]}}"#, text())
}

fn integer() -> String {
    format!(
        r#"{{"type":"integer","minimum":-{0},"maximum":{0}}}"#,
        limits::INTEGER
    )
}

fn layer() -> String {
    format!(
        r#"{{"type":"integer","minimum":{},"maximum":{}}}"#,
        i32::MIN,
        i32::MAX
    )
}

fn cell() -> String {
    format!(
        r#"{{"type":"array","items":{0},"minItems":2,"maxItems":2}}"#,
        integer()
    )
}

/// The schema of member `name` of a `draw_road`, for the members whose
/// schema is the road's own.
fn road_member(kind: &str, name: &str) -> Option<String> {
    if kind != "draw_road" {
        return None;
    }
    Some(match name {
        "points" => format!(
            r#"{{"type":"array","items":{0},"minItems":2,"maxItems":{1},"description":"The road's points: plane tiles [x, y] of the catalog's active view, 2 to {1}, in drawing order, no tile twice in a row, consecutive tiles at most {2} apart along x and along y, and a line of at most {4} tiles over all segments, each joint counted once (past that, action.budget). The centre is the square of 2 * radius + 1 tiles on a side centred on every tile of the straight tile line between consecutive points, clipped to the active view; the bank (when the style has one) is the ring of the style's bank width around it. More than {3} tiles of centre and bank together refuse the whole road with input.budget, never cut short."}}"#,
            cell(),
            limits::ROAD_POINTS,
            limits::RAMP_STEPS,
            limits::CELLS,
            limits::ROAD_LINE_TILES
        ),
        "heights" => format!(
            r#"{{"anyOf":[{{"type":"array","items":{{"type":"integer","minimum":-{0},"maximum":{0}}}}},{{"type":"null"}}],"description":"One height per point, recorded rather than read from the world (read them with the tile tool; a road continued from another starts at the height where that one ended), when the style has heights (the catalog tool lists road_styles and their heights); null when it has none. Each must lie in the catalog's editing.heights range. Between consecutive points the centre is graded as a ramp is: with s the dot product of (tile - a) and (b - a) and L2 the squared distance from a to b, a tile with 0 <= s <= L2 gets h(a) + (h(b) - h(a)) * s / L2, rounded to the nearest whole number with an exact half rounded up; where segments overlap, the later one wins; a tile beyond a turn's corner that no segment spans gets the corner point's height; tiles before the first point and past the last are left unchanged, so a continued road joins without a step. grade: each graded tile becomes its grade. carve: the heights are the bed itself, and each graded tile becomes the bed where it is above it and stays where it is at or below it, never raised, so a river through a dip stays a dip; the style's carve depth is only a hint for how far below the ground to put a new bed (read the ground with the tile tool and subtract it), and a continued river starts at the bed the tile tool reads at the joint. Tiles of map chunks that do not exist, and tiles already at their height, are left out; the bank's heights are never changed."}}"#,
            limits::ROAD_HEIGHT
        ),
        "style" => format!(
            r#"{{"type":"string","maxLength":{},"pattern":"^[^\\u0000]*$","description":"The name of a road style in the catalog's editing.road_styles (the catalog tool lists them as road_styles): its grid, its centre value or palette, its radius, its bank, its heights and its walls. The style is read from the catalog when the step is prepared. The whole road is one change and one undo step: one terrain.set on the style's grid for centre and bank, then one on height, then one object.insert per wall piece. A tile already holding its value is left out. Walls: when the style has walls, a piece goes on every tile of the road's 4-connected centre line (between consecutive points, each step one tile along x or along y, traced from the point smaller in x, then y, and along x when the straight line crosses a corner, so a wall drawn backwards covers the same tiles; a style with walls has a radius of at least 1, which covers the line, and a radius of 0 is refused with input.invalid), except tiles that already hold one of the style's pieces, which are skipped so a redrawn wall does not stack. Each piece is the style's prototype for its sides mask: north (y - 1) 1, east (x + 1) 2, south (y + 1) 4, west (x - 1) 8, summed over the neighbours on the same line; at the line's first and last tile a neighbour holding an existing piece of the style counts too, wherever it is, so a wall continued from another joins it; and an existing piece of the style on or beside the line's first or last tile, in the active view (one outside it joins the new end piece but is never written), whose sides change because of the new wall is turned into the style's piece for its new mask in the same change, keeping its uid, fields and inventory (a note lists them; they are not in applied.placed). No other existing piece is changed. Each piece goes on top of its tile's stack with a new uid and its grant's render layer and defaults; the edit reports the uids as applied.placed, a list in insertion order (tiles in increasing x, then y), and warns when pieces land on tiles that already hold other objects. More than {} pieces placed and turned together refuse the whole road with input.budget."}}"#,
            limits::TEXT_BYTES,
            limits::ROAD_WALL_PIECES
        ),
        "radius" => format!(
            r#"{{"anyOf":[{{"type":"integer","minimum":0,"maximum":{0}}},{{"type":"null"}}],"description":"The centre's radius, 0 (the line alone) to {0}, or null for the style's radius."}}"#,
            limits::RAMP_RADIUS
        ),
        "seed" => format!(
            r#"{{"anyOf":[{{"type":"integer","minimum":0,"maximum":{}}},{{"type":"null"}}],"description":"The scatter seed when the style's centre or bank uses a palette, which draws each tile's value by weight from the seed and the tile alone; null when the style uses no palette. One seed drives centre and bank, which do not overlap."}}"#,
            u32::MAX
        ),
        _ => return None,
    })
}

/// The schema of member `name` of a `scatter_objects` (ADR 0026), for the
/// members whose schema is its own.
fn scatter_member(kind: &str, name: &str) -> Option<String> {
    if kind != "scatter_objects" {
        return None;
    }
    Some(match name {
        "entries" => format!(
            r#"{{"type":"array","items":{{"type":"object","properties":{{"proto":{0},"weight":{{"type":"integer","minimum":1,"maximum":{1}}},"mix":{0},"variant":{0}}},"required":["proto","weight"],"additionalProperties":false}},"minItems":1,"maxItems":{2},"description":"The kinds of object to scatter over the tiles in cells, each a prototype granted by the catalog's editing.objects (the catalog tool lists them), drawn as often as its weight says; mix or variant, not both, gives its look as for place (the catalog tool's prototypes list both under world_variants). The order is part of the draw. Every new object gets a new uid and its grant's render layer and defaults, all in one change and one undo step; the edit reports the uids as applied.placed, a list by increasing x, then y, and its first note counts the objects by prototype and the tiles left free. An object covers its prototype's catalog footprint from its tile on. A drawn tile stays free when the object would cover a tile another top-level object covers, or one without ground. More than {3} objects refuse the whole action with input.budget; none is change.none. The same cells, settings and seed in the same world always place the same objects."}}"#,
            text(),
            limits::SCATTER_WEIGHT,
            limits::SCATTER_ENTRIES,
            limits::SCATTERED_OBJECTS
        ),
        "density" => format!(
            r#"{{"type":"integer","minimum":1,"maximum":{0},"description":"How many of {0} tiles are drawn for an object. Fewer get one when distance is above 1, ground is occupied or ground names values."}}"#,
            limits::SCATTER_DENSITY
        ),
        "distance" => format!(
            r#"{{"type":"integer","minimum":1,"maximum":{},"description":"The least distance in tiles between two objects of the entries' prototypes, new ones and those already in the world, measured straight between the nearest two tiles they cover: 1 lets neighbours touch, 2 keeps the eight tiles around an object free."}}"#,
            limits::SCATTER_DISTANCE
        ),
        "ground" => format!(
            r#"{{"anyOf":[{{"type":"object","properties":{{"grid":{0},"values":{{"type":"array","items":{0},"minItems":1,"maxItems":{1},"uniqueItems":true}}}},"required":["grid","values"],"additionalProperties":false}},{{"type":"null"}}],"description":"The ground the objects may stand on: every tile an object covers must hold one of values on ground grid grid (1 to {1} values, distinct and in increasing byte order), so that nothing is placed on water, say. null for any ground."}}"#,
            text(),
            limits::SCATTER_GROUND
        ),
        "seed" => format!(
            r#"{{"type":"integer","minimum":0,"maximum":{},"description":"The scatter seed; choose a new one for a different pattern."}}"#,
            u32::MAX
        ),
        _ => return None,
    })
}

/// The schema of member `name` of a draw-order edit, `reorder` or
/// `set_sub_layer` (ADR 0024), for the members they do not share.
fn order_member(kind: &str, name: &str) -> Option<String> {
    Some(match (kind, name) {
        ("reorder", "to") => r#"{"enum":["up","down","top","bottom"],"description":"Where the object goes among the objects of its own render layer and sub-layer on its tile, which are drawn in the order the tile lists them, the later in front: up is in front of the next one, down behind the previous one, top in front of all of them, bottom behind all of them. Only the object's place in that list changes, never its render layer or sub-layer, and objects of other render layers and sub-layers keep their own order. Its prototype must be granted by the catalog's editing.objects (grant.missing) and the object placed on a tile of the catalog's active view. An object that is already there is refused with change.none, saying what lies beyond: another render layer, another sub-layer (see set_sub_layer) or nothing. An object belongs to its own tile, whatever its footprint; objects of neighbouring tiles are not reordered. Objects without a stored layer count as a group of their own, because the editor does not know their prototype's layer. The renderer first compares how far to the front an object's footprint reaches and, in an isometric view, whether it lies flat or stands: between objects that differ in that, the edit is saved but the picture and the stack tool's answer may not change."}"#.to_owned(),
        ("set_sub_layer", "sub_layer") => format!(
            r#"{{"type":"integer","minimum":{},"maximum":{},"description":"The object's new sub-layer. On a tile, objects are drawn by render layer, then by sub-layer, the higher in front, then in the order the tile lists them (see reorder). An object without one is on 0. The object's place in the tile's list and its render layer do not change. Its prototype must be granted by the catalog's editing.objects (grant.missing) and the object placed on a tile of the catalog's active view. The sub-layer it already has is refused with change.none. The renderer first compares how far to the front an object's footprint reaches and, in an isometric view, whether it lies flat or stands: between objects that differ in that, the edit is saved but the picture and the stack tool's answer may not change."}}"#,
            i16::MIN,
            i16::MAX
        ),
        _ => return None,
    })
}

/// The schema of member `name` when `kind` has one of its own.
fn own_member(kind: &str, name: &str) -> Option<String> {
    road_member(kind, name)
        .or_else(|| order_member(kind, name))
        .or_else(|| scatter_member(kind, name))
}

/// The schema of member `name` of an action of `kind`.
fn member(kind: &str, name: &str) -> String {
    if let Some(schema) = own_member(kind, name) {
        return schema;
    }
    match name {
        "x" | "y" => integer(),
        "layer" => layer(),
        "cells" => format!(
            r#"{{"type":"array","items":{},"minItems":1,"maxItems":{},"uniqueItems":true,"description":"Cells [x, y], distinct and in increasing order of x, then y."}}"#,
            cell(),
            limits::CELLS
        ),
        "value" => format!(
            r#"{{"description":"The field's new value: any JSON value, at most {} levels deep, {} values, {} members in an object and {} bytes encoded; integers within the World range."}}"#,
            limits::FIELD_VALUE_DEPTH,
            limits::FIELD_VALUE_ENTRIES,
            limits::OBJECT_KEYS,
            limits::FIELD_VALUE_BYTES
        ),
        "target" if kind == "flatten_heights" => format!(
            r#"{{"type":"integer","minimum":-{0},"maximum":{0},"description":"The height to flatten each cell to. Needs the catalog's editing.heights range (the catalog tool reports it as heights), and target must lie in it. Each cell becomes target, wherever it was, also a cell outside the range, which is how one is brought back into it. Cells already at target, and cells of map chunks that do not exist, are left out."}}"#,
            limits::HEIGHT_TARGET
        ),
        "target" => format!(
            r#"{{"anyOf":[{{"type":"null"}},{{"type":"object","properties":{{"kind":{{"const":"anchor"}},"plane":{0},"anchor":{0}}},"required":["kind","plane","anchor"],"additionalProperties":false}},{{"type":"object","properties":{{"kind":{{"const":"location"}},"plane":{0},"layer":{1},"at":{2}}},"required":["kind","plane","layer","at"],"additionalProperties":false}}],"description":"Where the portal leads, or null to clear it."}}"#,
            text(),
            layer(),
            cell()
        ),
        "contiguous" => r#"{"type":"boolean","description":"The fill rule. true: set proto on the cells joined to the start cell (x, y) through edge neighbours (not diagonals) that hold the same value as the start cell (an empty start cell matches empty cells), within the catalog's active view. false: set proto on every cell of the active view that holds the same value as the start cell (an empty start cell matches empty cells). With by_terrain, cells match by terrain instead of by value (see by_terrain). The start cell must be in the active view; cells already holding proto are left out."}"#.to_owned(),
        "palette" => format!(
            r#"{{"type":"string","maxLength":{},"pattern":"^[^\\u0000]*$","description":"The name of a palette in the catalog's editing.palettes (the catalog tool lists them) for this grid. The palette is read from the catalog when the step is prepared: each cell gets one of its values, drawn by weight from the seed and the cell alone. Cells already holding their drawn value are left out."}}"#,
            limits::TEXT_BYTES
        ),
        "seed" if kind == "scatter_terrain" => format!(
            r#"{{"type":"integer","minimum":0,"maximum":{},"description":"The scatter seed. The same seed, palette and cell always draw the same value; choose a new one for a different pattern."}}"#,
            u32::MAX
        ),
        "amount" => format!(
            r#"{{"anyOf":[{{"type":"integer","minimum":-{0},"maximum":-1}},{{"type":"integer","minimum":1,"maximum":{0}}}],"description":"How much to raise (positive) or lower (negative) the tile height of each cell, once each, never 0. Needs the catalog's editing.heights range (the catalog tool reports it as heights): each cell becomes its height plus amount, kept from min to max. Cells at or beyond the end of the range the amount moves toward, and cells of map chunks that do not exist, are left out. A cell beyond the other end moves by amount and is kept in the range; if amount does not bring it into the range, the whole action is refused, naming the amount it needs."}}"#,
            limits::HEIGHT_AMOUNT
        ),
        // An integer from 1 to 1 rather than a const, so that 1.0, which
        // JSON Schema's integer admits, is admitted alike everywhere.
        "kernel" => format!(
            r#"{{"type":"integer","minimum":{0},"maximum":{0},"description":"The smoothing rule's version; only {0} exists. Needs the catalog's editing.heights range (the catalog tool reports it as heights). Each cell becomes the weighted mean of the 5 x 5 tiles centred on it, weighted 1, 4, 6, 4, 1 across times 1, 4, 6, 4, 1 down (the cell itself 36 of 256), rounded to the nearest whole number, an exact half toward the cell's own height. Every height read is the committed one, clamped into the range, so the result is always in the range and the order of cells does not matter. Tiles not listed in cells are read too; a tile outside the catalog's active view or in a map chunk that does not exist is left out of the mean, so cells within two tiles of the view's edge depend on where it ends. Cells whose height would not change, and cells of map chunks that do not exist, are left out. A repeated action smooths further until the ground rests; an even slope is kept where all 25 tiles are read."}}"#,
            limits::SMOOTH_KERNEL
        ),
        "objects" => format!(
            r#"{{"type":"array","items":{{"type":"object","properties":{{"proto":{0},"offset":{{"type":"array","items":{{"type":"integer","minimum":-{1},"maximum":{1}}},"minItems":2,"maxItems":2}},"mix":{0},"variant":{0}}},"required":["proto","offset"],"additionalProperties":false}},"minItems":1,"maxItems":{2},"description":"A stamp: the objects to place, in the order they are inserted, each a prototype granted by the catalog's editing.objects (the catalog tool lists them) and its offset [dx, dy] from the anchor tile (x, y), after any rotation or mirroring the caller applied; mix or variant, not both, gives its look as for place (the catalog tool's prototypes list both under world_variants). Each object goes on top of the stack of the tile at (x + dx, y + dy), with a new uid and its grant's render layer and defaults, all in one change. The whole stamp is refused if any object's prototype is not granted or does not have its look, or its tile is outside the catalog's active view. Two objects may share a tile, and a tile may already hold objects: the edit's warnings say so, and each new one is stacked on top. The edit reports the new uids as applied.placed, a list in this order. With names of World identifiers (at most 128 bytes), {2} objects fit well inside the request's 64 KiB."}}"#,
            text(),
            limits::STAMP_OFFSET,
            limits::STAMP_OBJECTS
        ),
        "proto" if matches!(kind, "paint" | "paint_stroke" | "fill_terrain") => format!(
            r#"{{"anyOf":[{},{{"type":"null"}}],"description":"The terrain value to write on grid, one the catalog's editing.terrain grants on it (the catalog tool lists them in terrain_palette), or null to erase: the cells then hold no terrain on grid. Erasing needs the grid's erase grant (the catalog tool lists the grids under erase); cells already without terrain on grid, and cells of map chunks that do not exist, are left out, so an erase never creates a chunk, and a map chunk the erase leaves wholly empty (no terrain on any grid, every height 0, no zones and no objects) is deleted; undo restores it. An erased tile draws no terrain transition edges."}}"#,
            text()
        ),
        "from" | "to" if kind == "cliff_heights" => format!(
            r#"{{"type":"array","items":{0},"minItems":2,"maxItems":2,"description":"{1} plane tile [x, y] of the cliff's straight line, in the catalog's active view. from and to are two different tiles at most {2} apart along x and along y. The line runs from from toward to, which decides the sides (see drop)."}}"#,
            integer(),
            if name == "from" { "The first" } else { "The last" },
            limits::RAMP_STEPS
        ),
        "from" | "to" => format!(
            r#"{{"type":"array","items":{0},"minItems":2,"maxItems":2,"description":"{1} plane tile [x, y] of the ramp, in the catalog's active view. from and to are two different tiles at most {2} apart along x and along y."}}"#,
            integer(),
            if name == "from" { "The first" } else { "The last" },
            limits::RAMP_STEPS
        ),
        "radius" if kind == "cliff_heights" => format!(
            r#"{{"type":"integer","minimum":1,"maximum":{},"description":"The cliff's corridor: the square of 2 * radius + 1 tiles on a side centred on every tile of the straight tile line from from to to, clipped to the catalog's active view: tiles outside it are never written. Only its tiles between the two ends are set: with s the dot product of (tile - from) and (to - from) and L2 the squared distance from from to to, the tiles with 0 <= s <= L2, the same tiles a ramp with these points and radius sets. Corridor tiles past either end are left unchanged, so a cliff continued straight on from another one's end joins it exactly. Tiles of map chunks that do not exist are left out. A corridor of more than {} tiles is refused whole, never cut short. At least 1: with 0 there would be no shelves, only the line's own tiles, which along x, along y or at 45 degrees all lie on the line (top) and on other lines form a one-tile staircase that drops across the line only at scattered side edges."}}"#,
            limits::RAMP_RADIUS,
            limits::CELLS
        ),
        "radius" => format!(
            r#"{{"type":"integer","minimum":0,"maximum":{},"description":"The ramp's corridor: the square of 2 * radius + 1 tiles on a side centred on every tile of the straight tile line from from to to (0 is the line alone), clipped to the catalog's active view: tiles outside it are never written. Only its tiles between the two ends are set (see from_height). Tiles of map chunks that do not exist are left out. A corridor of more than {} tiles is refused whole, never cut short."}}"#,
            limits::RAMP_RADIUS,
            limits::CELLS
        ),
        "from_height" | "to_height" => format!(
            r#"{{"type":"integer","minimum":-{0},"maximum":{0},"description":"The height at {1}, recorded rather than read from the world (read it with the tile tool; a ramp continued from another starts at the height where that one ended). Needs the catalog's editing.heights range (the catalog tool reports it as heights), and both end heights must lie in it. Only the corridor tiles between the two ends are set: with s the dot product of (tile - from) and (to - from) and L2 the squared distance from from to to, the tiles with 0 <= s <= L2. Each gets from_height + (to_height - from_height) * s / L2, rounded to the nearest whole number with an exact half rounded up, so each row across the ramp is level. Corridor tiles past either end are left unchanged, so a ramp continued straight on from another one's end joins it without a step; where the continued ramp turns, a step can remain at the overlapped corner. Tiles already at their height are left out."}}"#,
            limits::RAMP_HEIGHT,
            if name == "from_height" { "from" } else { "to" }
        ),
        "drop" => r#"{"enum":["left","right"],"description":"Which side of the line drops to bottom, seen from from looking toward to on the plane with x growing to the right and y growing downward (as the tile coordinates are). Exactly: with (dx, dy) = to - from, a tile (x, y) lies at c = dx * (y - from_y) - dy * (x - from_x); c < 0 is left and c > 0 is right. So a cliff drawn toward growing x drops to smaller y with left and to larger y with right. Tiles on the drop side become bottom; every other tile, including those exactly on the line (c = 0), becomes top."}"#.to_owned(),
        "top" | "bottom" => format!(
            r#"{{"type":"integer","minimum":-{0},"maximum":{0},"description":"The height of the cliff's {1} shelf, recorded rather than read from the world (read it with the tile tool). top must be above bottom. Needs the catalog's editing.heights range (the catalog tool reports it as heights), and both heights must lie in it. Every edge between two set tiles on different sides of the line then drops by exactly top - bottom. A cliff has no walkable or check_walkable: when the World profile has movement (the overview tool reports it), a drop of at most movement.max_step is refused with target.unsupported as a step; use flatten_heights for that. Tiles already at their height are left out."}}"#,
            limits::CLIFF_HEIGHT,
            if name == "top" { "high" } else { "low" }
        ),
        "protos" => format!(
            r#"{{"anyOf":[{{"type":"array","items":{0},"minItems":1,"maxItems":{1},"uniqueItems":true}},{{"type":"null"}}],"description":"Which object prototypes to remove: 1 to {1} prototypes the catalog's editing.objects grants (the catalog tool lists them), distinct and in increasing byte order, or null for every granted prototype. Every top-level object on the tiles in cells (each a tile of the catalog's active view) whose prototype is granted and in protos is removed with its inventory, objects with and without a uid alike, as one change and one undo step: tile by tile in the order of cells, and on each tile from the top of its stack down. Objects whose prototype the catalog does not grant stay, and a note counts them. A prototype in protos the catalog does not grant is refused with grant.missing; more than {2} objects to remove refuse the whole action with input.budget, naming the count (remove them in smaller areas); no object to remove is change.none. The first note sums up the removal: the objects by prototype, the inventory deleted with them, the uids freed (do not reuse them) and any portal or anchor that targets a cleared tile."}}"#,
            text(),
            limits::FILTER_PROTOS,
            limits::REMOVED_OBJECTS
        ),
        "name" | "parent" => optional_text(),
        "zone" if kind == "paint_zones" => optional_text(),
        _ => text(),
    }
}

/// The schema of the `action` argument: one choice per kind, each with
/// exactly its members, all required (`null` for an absent option) but a
/// height edit's optional `walkable`, a ramp's or road's optional
/// `check_walkable`, a stroke's, fill's or road's optional `by_terrain`,
/// a `remove_objects`'s optional `skip_layers`, a `place`'s optional
/// `facing`, and its and a `set_look`'s optional `mix` or `variant`. The
/// choices are an `anyOf`, which more hosts take than `oneOf`; their `kind`
/// consts already exclude each other. Fixed-length arrays are `items` with
/// `minItems` and `maxItems`, which draft-07 and 2020-12 read alike.
pub fn action_schema() -> String {
    let revision = r#"{"type":"string","pattern":"^[0-9a-f]{64}$","description":"The sandbox revision the action was made for: state.revision."}"#;
    let mut kinds = String::new();
    let mut choices = String::new();
    for (index, (kind, members)) in KINDS.iter().enumerate() {
        if index > 0 {
            kinds.push(',');
            choices.push(',');
        }
        let _ = write!(kinds, "\"{kind}\"");
        let mut properties = format!(r#""kind":{{"const":"{kind}"}}"#);
        let mut required = String::from(r#""kind""#);
        for name in *members {
            let _ = write!(properties, r#","{name}":{}"#, member(kind, name));
            let _ = write!(required, r#","{name}""#);
        }
        if WALKABLE_KINDS.contains(kind) {
            let _ = write!(properties, r#","walkable":{WALKABLE}"#);
        }
        if CHECK_WALKABLE_KINDS.contains(kind) {
            let schema = if *kind == "draw_road" {
                ROAD_CHECK_WALKABLE
            } else {
                CHECK_WALKABLE
            };
            let _ = write!(properties, r#","check_walkable":{schema}"#);
        }
        if BY_TERRAIN_KINDS.contains(kind) {
            let schema = if *kind == "draw_road" {
                ROAD_BY_TERRAIN
            } else {
                BY_TERRAIN
            };
            let _ = write!(properties, r#","by_terrain":{schema}"#);
        }
        if *kind == "remove_objects" {
            let _ = write!(properties, r#","skip_layers":{}"#, skip_layers());
        }
        if *kind == "place" {
            let _ = write!(properties, r#","facing":{}"#, facing());
        }
        if LOOK_KINDS.contains(kind) {
            for name in ["mix", "variant"] {
                let _ = write!(properties, r#","{name}":{}"#, look(kind, name));
            }
        }
        let _ = write!(properties, r#","expected":{revision}"#);
        required.push_str(r#","expected""#);
        let _ = write!(
            choices,
            r#"{{"type":"object","properties":{{{properties}}},"required":[{required}],"additionalProperties":false}}"#
        );
    }
    format!(
        r#"{{"type":"object","properties":{{"kind":{{"enum":[{kinds}]}}}},"required":["kind","expected"],"anyOf":[{choices}],"description":"One Action in the Action JSON form (docs/SANDBOX.md): kind and exactly that kind's members, every one present (but a height edit's walkable, a ramp's or road's check_walkable, a stroke's, fill's or road's by_terrain, a remove_objects's skip_layers and a place's facing, which may be left out), null for an absent option. Strings count UTF-8 bytes on the server: at most {} bytes."}}"#,
        limits::TEXT_BYTES
    )
}

/// `action` with the numbers its integer members hold written as
/// integers when they have no fraction (`3.0`, `3e0`), as JSON Schema's
/// `integer` admits them, so that the decoder, which reads integers as
/// written, takes what the schema takes. Only the members that are
/// integers in every action are rewritten: `x`, `y`, `layer`, `seed`,
/// `amount`, `kernel`, a ramp's `radius`, `from_height`, `to_height` and
/// the two integers of its `from` and `to`, a cliff's `radius`, `top`,
/// `bottom`, `from` and `to`, a flatten's `target`, a `sub_layer`, a scatter's
/// `density`, `distance` and the `weight` of its entries, the cells
/// of `cells`, a stamp
/// object's `offset`, and a portal target's `layer` and `at`; a field `value`
/// is never touched, so it keeps its kind; the decoder then gives it
/// `serde_json`'s form (docs/ENGINE.md, Field values). A height edit's
/// `walkable` of `false`, a ramp's or road's `check_walkable` of `false`
/// and a stroke's, fill's or road's `by_terrain` of `false` are dropped: the Action JSON
/// form writes each only as `true`.
pub fn normalized(action: &Value) -> Value {
    let kind = action.get("kind").and_then(Value::as_str);
    let height_edit = kind.is_some_and(|kind| WALKABLE_KINDS.contains(&kind));
    let ramp = kind.is_some_and(|kind| CHECK_WALKABLE_KINDS.contains(&kind));
    let terrain = kind.is_some_and(|kind| BY_TERRAIN_KINDS.contains(&kind));
    let mut action = action.clone();
    if let Value::Object { members, .. } = &mut action {
        // A height edit's `walkable` of false is the action without it,
        // the Action JSON form's one form.
        // So are a ramp's `check_walkable` and a stroke's or fill's
        // `by_terrain` of false.
        for (applies, name) in [
            (height_edit, "walkable"),
            (ramp, "check_walkable"),
            (terrain, "by_terrain"),
        ] {
            if applies {
                members.retain(|member| {
                    member.key != name || !matches!(member.value, Value::Bool { value: false, .. })
                });
            }
        }
        for member in members {
            match member.key.as_str() {
                "x" | "y" | "layer" | "seed" | "amount" | "kernel" | "radius" | "from_height"
                | "to_height" | "top" | "bottom" | "sub_layer" | "density" | "distance" => {
                    whole(&mut member.value);
                }
                // A ramp's or cliff's point, or a road's heights.
                "from" | "to" | "heights" => pair(&mut member.value),
                "cells" | "points" => {
                    if let Value::Array { items, .. } = &mut member.value {
                        items.iter_mut().for_each(pair);
                    }
                }
                "entries" => {
                    if let Value::Array { items, .. } = &mut member.value {
                        for item in items {
                            if let Value::Object { members, .. } = item {
                                members
                                    .iter_mut()
                                    .filter(|member| member.key == "weight")
                                    .for_each(|member| whole(&mut member.value));
                            }
                        }
                    }
                }
                "objects" => {
                    if let Value::Array { items, .. } = &mut member.value {
                        for item in items {
                            if let Value::Object { members, .. } = item {
                                members
                                    .iter_mut()
                                    .filter(|member| member.key == "offset")
                                    .for_each(|member| pair(&mut member.value));
                            }
                        }
                    }
                }
                "target" => {
                    // A flatten's target height, or a portal's target.
                    whole(&mut member.value);
                    if let Value::Object { members, .. } = &mut member.value {
                        for member in members {
                            match member.key.as_str() {
                                "layer" => whole(&mut member.value),
                                "at" => pair(&mut member.value),
                                _ => {}
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    action
}

/// The items of an array, each made [`whole`].
fn pair(value: &mut Value) {
    if let Value::Array { items, .. } = value {
        items.iter_mut().for_each(whole);
    }
}

/// A number with no fraction, of magnitude within the World range,
/// written as an integer.
fn whole(value: &mut Value) {
    if let Value::Float {
        value: number,
        span,
    } = *value
        && number.fract() == 0.0
        && number.abs() <= 9_007_199_254_740_991.0
    {
        #[allow(clippy::cast_possible_truncation)]
        let integer = number as i64;
        *value = Value::Integer {
            value: integer,
            span,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::{KINDS, action_schema, normalized};
    use tilewright_jsonc::{Document, Limits, Segment};

    #[test]
    fn the_kinds_are_the_decoders_and_the_schema_is_json() {
        let schema: serde_json::Value = serde_json::from_str(&action_schema()).unwrap();
        let choices = schema["anyOf"].as_array().unwrap();
        assert_eq!(choices.len(), KINDS.len());
        for ((kind, members), choice) in KINDS.iter().zip(choices) {
            assert_eq!(choice["properties"]["kind"]["const"], *kind);
            let required: Vec<&str> = choice["required"]
                .as_array()
                .unwrap()
                .iter()
                .map(|name| name.as_str().unwrap())
                .collect();
            assert_eq!(required.len(), members.len() + 2, "{kind}");
            assert!(members.iter().all(|name| required.contains(name)), "{kind}");
        }
    }

    #[test]
    fn only_integer_members_are_rewritten() {
        let parse = |text: &str| Document::parse(text, &Limits::default()).unwrap();
        let action = parse(
            r#"{"x":3.0,"y":-0.0,"layer":1e0,"sub_layer":-2.0,"cells":[[1.0,2]],"target":{"layer":2.0,"at":[4.0,5.0],"plane":1.0},"objects":[{"proto":2.0,"offset":[-1.0,6e0]}],"value":7.0,"uid":1.5,"other":2.0}"#,
        );
        // A flatten's target height.
        let flatten = normalized(parse(r#"{"target":-8.0}"#).root());
        assert_eq!(flatten.get("target").unwrap().as_i64(), Some(-8));
        let rewritten = normalized(action.root());
        for (pointer, integer) in [
            ("/x", Some(3)),
            ("/y", Some(0)),
            ("/layer", Some(1)),
            ("/sub_layer", Some(-2)),
            ("/cells/0/0", Some(1)),
            ("/target/layer", Some(2)),
            ("/target/at/1", Some(5)),
            ("/target/plane", None),
            ("/objects/0/offset/0", Some(-1)),
            ("/objects/0/offset/1", Some(6)),
            ("/objects/0/proto", None),
            ("/value", None),
            ("/uid", None),
            ("/other", None),
        ] {
            let path: Vec<Segment<'_>> = pointer[1..]
                .split('/')
                .map(|part| {
                    part.parse::<usize>()
                        .map_or(Segment::Key(part), Segment::Index)
                })
                .collect();
            let value = rewritten.pointer(&path).unwrap();
            assert_eq!(value.as_i64(), integer, "{pointer}");
        }
        // A fraction, or a magnitude past the World range, stays a number.
        let kept = normalized(parse(r#"{"x":3.5,"y":1e300}"#).root());
        assert_eq!(kept.get("x").unwrap().as_i64(), None);
        assert_eq!(kept.get("y").unwrap().as_i64(), None);
    }
}
