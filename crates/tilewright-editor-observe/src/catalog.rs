// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! `catalog`: the editor catalog's prototypes and the terrain and zone
//! palettes, optionally filtered as the desktop Place palette filters, and
//! the scatter palettes (`editing.palettes`) when the catalog has any, and
//! the granted height range (`editing.heights`) when it has one, the
//! grids it grants erasing on (`editing.terrain[].erase`) when there are
//! any, and the road styles (`editing.road_styles`) when it has any.
use crate::limits::{
    MAXIMUM_FIELDS, MAXIMUM_PROTOTYPES, MAXIMUM_TERRAIN_CHOICES, MAXIMUM_VARIANTS, MAXIMUM_ZONES,
};
use crate::node::{Bounded, Map, Node, Pager};
use crate::world::Observed;
use tilewright_editor_preview::{
    MAXIMUM_PALETTE_ENTRIES, MAXIMUM_PALETTES, MAXIMUM_ROAD_STYLES, PreviewCatalog, RoadHeights,
    RoadPaint,
};
use tilewright_editor_ui::{
    tools::{TerrainName, palette_matches, terrain_name},
    zones,
};
use tilewright_source::World;

pub const FORMAT: &str = "tilewright.editor-catalog/1";

/// The catalog listing. `filter` keeps what contains it, ignoring case, as
/// [`palette_matches`] decides: prototype ids, terrain values and zone ids.
pub fn report(observed: &Observed, filter: Option<&str>) -> Map {
    report_paged(observed, filter, &Bounded)
}

/// The pageable lists of the report, by their path in it. `palettes` is
/// in the report only when the catalog has `editing.palettes`.
pub const SECTIONS: [&str; 4] = ["prototypes", "terrain_palette", "zone_palette", "palettes"];

/// [`report`] with its [`SECTIONS`] listed as `pager` decides.
pub fn report_paged(observed: &Observed, filter: Option<&str>, pager: &dyn Pager) -> Map {
    let world = observed.world();
    let keep = |id: &str| filter.is_none_or(|filter| palette_matches(id, filter));
    let header = observed
        .header(FORMAT)
        .with("catalog", observed.catalog_status(true))
        .optional_text("match", filter);
    let Some(catalog) = observed.catalog() else {
        let none = |(): ()| Node::Null;
        return header
            .paged(pager, "prototypes", "prototypes", [], 0, none)
            .paged(pager, "terrain_palette", "terrain_palette", [], 0, none)
            .paged(pager, "zone_palette", "zone_palette", [], 0, none);
    };
    let editing = catalog.editing();
    let prototypes = catalog.prototypes().filter(|(proto, _, _)| keep(proto));
    // Built only for the prototypes listed; the rest are counted.
    let prototype = |(proto, resource, anchor): (&str, &str, &'static str)| -> Node {
        let grant = editing.objects.get(proto);
        let terrain = editing
            .terrain
            .iter()
            .filter(|(_, values)| values.contains(proto))
            .map(|(grid, _)| grid.as_str());
        let placement = catalog.placement(proto).unwrap_or_default();
        let entry = faced(
            placed(
                Map::new()
                    .text("proto", proto)
                    .text("resource", resource)
                    .with("anchor", Node::Text(anchor.into())),
                placement,
            ),
            catalog.facing(proto),
        );
        let entry = varied(entry, world, catalog, proto);
        // Only on an entry that sets it, so every other report is unchanged.
        match catalog.animation(proto) {
            Some(animation) => entry.with("animation", animated(animation)),
            None => entry,
        }
        .with("placeable", grant.is_some())
        .optional_text("layer", grant.map(|grant| grant.layer.as_str()))
        .bounded(
            "fields",
            grant.into_iter().flat_map(|grant| &grant.fields),
            MAXIMUM_FIELDS,
            |field| Node::Text(field.clone()),
        )
        .bounded(
            "defaults",
            grant.into_iter().flat_map(|grant| &grant.defaults),
            MAXIMUM_FIELDS,
            |(name, _)| Node::Text(name.clone()),
        )
        .with("portal", grant.is_some_and(|grant| grant.portal))
        .ids("terrain", terrain)
        .into()
    };
    // The same choices as the desktop palettes (`tools::terrain_palette`
    // and `tools::zone_palette`), filtered before they are bounded.
    let terrain = editing.terrain.iter().flat_map(|(grid, values)| {
        values
            .iter()
            .filter(|value| keep(value))
            .map(move |value| (grid, value))
    });
    let plane = world.planes().get(catalog.view().0);
    let zones = plane
        .into_iter()
        .flat_map(|plane| plane.zones.keys().map(move |id| (plane, id.as_str())))
        .filter(|(_, id)| keep(id));
    let report = header
        .paged(
            pager,
            "prototypes",
            "prototypes",
            prototypes,
            MAXIMUM_PROTOTYPES,
            prototype,
        )
        .paged(
            pager,
            "terrain_palette",
            "terrain_palette",
            terrain,
            MAXIMUM_TERRAIN_CHOICES,
            |(grid, value)| terrain_choice(world, grid, value),
        )
        .paged(
            pager,
            "zone_palette",
            "zone_palette",
            zones,
            MAXIMUM_ZONES,
            |(plane, id)| {
                Map::new()
                    .text("id", id)
                    .optional_text("name", zones::display_name(plane, id))
                    .into()
            },
        );
    let report = palettes(report, editing, &keep, pager);
    road_styles(grants(report, editing), editing, &keep)
}

/// A prototype's placement members (ADR 0021), each only when its catalog
/// entry sets it, so every report of another catalog is unchanged.
fn placed(entry: Map, placement: tilewright_editor_preview::Placement) -> Map {
    let entry = match placement.pivot {
        Some([x, y]) => entry.with("pivot", Node::List(vec![number(x), number(y)])),
        None => entry,
    };
    let entry = match placement.scale {
        Some(scale) => entry.with("scale", number(scale)),
        None => entry,
    };
    match placement.footprint {
        Some(tiles) => entry.with(
            "footprint",
            Node::List(
                tiles
                    .iter()
                    .map(|side| Node::Integer(i64::from(*side)))
                    .collect(),
            ),
        ),
        None => entry,
    }
}

/// A prototype's `facing` member (ADR 0022), only when its catalog entry
/// sets it, so every report of another catalog is unchanged: the field,
/// each mapped value with its resource in byte order, and the clockwise
/// order when the entry gives one. A member holds at most
/// [`tilewright_editor_preview::MAXIMUM_FACINGS`] values, so the lists
/// stay bounded.
fn faced(entry: Map, facing: Option<&tilewright_editor_preview::Facing>) -> Map {
    let Some(facing) = facing else {
        return entry;
    };
    // In byte order; a value mapped to an animation (ADR 0023) has
    // `animation` in place of `resource`.
    let resources = facing
        .mapped()
        .into_iter()
        .map(|value| {
            let item = Map::new().text("value", value);
            match (facing.resources.get(value), facing.animations.get(value)) {
                (Some(resource), _) => item.text("resource", resource),
                (None, Some(animation)) => item.with("animation", animated(animation)),
                (None, None) => item,
            }
            .into()
        })
        .collect();
    let member = Map::new()
        .text("field", &facing.field)
        .with("resources", Node::List(resources));
    let member = if facing.order.is_empty() {
        member
    } else {
        member.ids("order", facing.order.iter().map(String::as_str))
    };
    entry.with("facing", Node::Map(member))
}

/// A prototype's looks (ADR 0025), only when it has variants in the World,
/// so every other report is unchanged: the World's variants and mixes, and
/// the art the catalog's `variants` member gives some of them.
fn varied(entry: Map, world: &World, catalog: &PreviewCatalog, proto: &str) -> Map {
    let Some(variants) = world.variants(proto) else {
        return entry;
    };
    let id = |id: &String| Node::Text(id.clone());
    let entry = entry.with(
        "world_variants",
        Map::new()
            .bounded("variants", variants.variants().keys(), MAXIMUM_VARIANTS, id)
            .bounded("mixes", variants.mixes().keys(), MAXIMUM_VARIANTS, id),
    );
    let Some(art) = catalog.variant_art(proto) else {
        return entry;
    };
    entry.bounded("variants", art.mapped(), MAXIMUM_VARIANTS, |variant| {
        let item = Map::new().text("variant", variant);
        match (art.resources.get(variant), art.animations.get(variant)) {
            (Some(resource), _) => item.text("resource", resource),
            (None, Some(animation)) => item.with("animation", animated(animation)),
            (None, None) => item,
        }
        .into()
    })
}

/// An `animation` member (ADR 0023), summed up in a few bounded numbers:
/// its mode, whether it is synced, how many frames it lists, and its
/// period in milliseconds (`null` when it never changes frame).
fn animated(animation: &tilewright_editor_preview::CatalogAnimation) -> Node {
    Map::new()
        .with("mode", Node::Text(animation.mode_name().into()))
        .with("sync", animation.sync)
        .count("frames", animation.frames.len())
        .with(
            "period_millis",
            animation.period_millis().map_or(Node::Null, |period| {
                Node::Integer(i64::try_from(period).unwrap_or(i64::MAX))
            }),
        )
        .into()
}

/// A catalog number as written: whole numbers as integers (`12`, not
/// `12.0`).
fn number(value: f64) -> Node {
    // Within ±2^53 a whole f64 is an exact integer.
    #[allow(clippy::cast_possible_truncation)]
    if value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_992.0 {
        Node::Integer(value as i64)
    } else {
        Node::Number(value)
    }
}

/// The granted height range and the grids erasing is granted on, each
/// only in a catalog that grants it.
fn grants(report: Map, editing: &tilewright_editor_preview::EditingCapabilities) -> Map {
    // Only a catalog with the grant has the member, so every report of
    // another catalog is unchanged.
    let report = match editing.heights {
        Some(grant) => report.with(
            "heights",
            Map::new()
                .with("min", Node::Integer(i64::from(grant.min)))
                .with("max", Node::Integer(i64::from(grant.max))),
        ),
        None => report,
    };
    // The grids whose `editing.terrain` entry grants erasing (`erase:
    // true`), where an edit may write no terrain. Only a catalog that
    // grants it on some grid has the member, so every report of another
    // catalog is unchanged. A grid is a profile ground grid, so the list
    // is as short as the profile's.
    if editing.terrain_erase.is_empty() {
        report
    } else {
        report.ids("erase", editing.terrain_erase.iter().map(String::as_str))
    }
}

/// A `terrain_palette` entry: its grid and value, and, for a value in a
/// terrain of the world's transitions, `terrain` and, for a variant,
/// `variant`. Only such a value has the members, so the report of a world
/// without transitions is unchanged.
fn terrain_choice(world: &tilewright_source::World, grid: &str, value: &str) -> Node {
    let row = Map::new().text("grid", grid).text("value", value);
    match terrain_name(world, grid, value) {
        TerrainName::Terrain(id) => row.text("terrain", id),
        TerrainName::Variant(id) => row.text("terrain", id).with("variant", true),
        TerrainName::Unnamed | TerrainName::Ungoverned => row,
    }
    .into()
}

/// `palettes`, the catalog's `editing.palettes` kept by name, after the
/// other lists and paged like them. Only a catalog with palettes has the
/// member, so every report of another catalog is unchanged.
fn palettes(
    report: Map,
    editing: &tilewright_editor_preview::EditingCapabilities,
    keep: &dyn Fn(&str) -> bool,
    pager: &dyn Pager,
) -> Map {
    if editing.palettes.is_empty() {
        return report;
    }
    report.paged(
        pager,
        "palettes",
        "palettes",
        editing.palettes.iter().filter(|(name, _)| keep(name)),
        MAXIMUM_PALETTES,
        |(name, palette)| {
            Map::new()
                .text("name", name)
                .text("grid", &palette.grid)
                .bounded(
                    "entries",
                    &palette.entries,
                    MAXIMUM_PALETTE_ENTRIES,
                    |(value, weight)| {
                        Map::new()
                            .text("value", value)
                            .with("weight", Node::Integer(i64::from(*weight)))
                            .into()
                    },
                )
                .into()
        },
    )
}

/// The keys of a wall table, by mask.
const MASK_KEYS: [&str; 16] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
];

/// `road_styles`, the catalog's `editing.road_styles` kept by name, each
/// as the catalog writes it: `center` and `bank` with `value` or
/// `palette`, `heights` as `"none"`, `"grade"` or `{"carve": depth}`, and
/// `walls` as `{"pieces": {"1": proto, ..., "15": proto}}` in mask order,
/// or `null`.
/// A catalog holds at most [`MAXIMUM_ROAD_STYLES`], so the list is never
/// cut. Only a catalog with styles has the member, so every report of
/// another catalog is unchanged.
fn road_styles(
    report: Map,
    editing: &tilewright_editor_preview::EditingCapabilities,
    keep: &dyn Fn(&str) -> bool,
) -> Map {
    if editing.road_styles.is_empty() {
        return report;
    }
    let paint = |map: Map, paint: &RoadPaint| match paint {
        RoadPaint::Value(value) => map.text("value", value),
        RoadPaint::Palette(palette) => map.text("palette", palette),
    };
    report.bounded(
        "road_styles",
        editing.road_styles.iter().filter(|(name, _)| keep(name)),
        MAXIMUM_ROAD_STYLES,
        |(name, style)| {
            let heights = match style.heights {
                RoadHeights::None => Node::Text("none".into()),
                RoadHeights::Grade => Node::Text("grade".into()),
                RoadHeights::Carve(depth) => {
                    Map::new().with("carve", Node::Integer(depth.into())).into()
                }
            };
            Map::new()
                .text("name", name)
                .text("grid", &style.grid)
                .with("center", paint(Map::new(), &style.center))
                .with("radius", style.radius)
                .with(
                    "bank",
                    style.bank.as_ref().map_or(Node::Null, |bank| {
                        paint(Map::new(), &bank.paint)
                            .with("width", bank.width)
                            .into()
                    }),
                )
                .with("heights", heights)
                .with(
                    "walls",
                    style.walls.as_ref().map_or(Node::Null, |walls| {
                        let pieces = walls.pieces.iter().fold(Map::new(), |map, (mask, proto)| {
                            map.text(MASK_KEYS[usize::from(*mask)], proto)
                        });
                        Map::new().with("pieces", pieces).into()
                    }),
                )
                .into()
        },
    )
}
