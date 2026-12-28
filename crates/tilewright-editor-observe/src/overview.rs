// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! `overview`: what a world holds and what its catalog grants.
use crate::limits::{
    MAXIMUM_FIELDS, MAXIMUM_GRANTS, MAXIMUM_LAYERS, MAXIMUM_PLANES, MAXIMUM_RENDER_LAYERS,
    MAXIMUM_TERRAINS, MAXIMUM_VIEW_ZONES,
};
use crate::node::{Bounded, Map, Node, Pager};
use crate::world::Observed;
use tilewright_editor_preview::PreviewCatalog;
use tilewright_editor_ui::zones;
use tilewright_source::{Plane, Projection, World};

pub const FORMAT: &str = "tilewright.editor-overview/1";

/// The pageable lists of the report, by their path in it.
pub const SECTIONS: [&str; 8] = [
    "profile.render_layers",
    "profile.terrains",
    "planes",
    "catalog.view_zones",
    "catalog.grants.movable_uids",
    "catalog.grants.fields",
    "catalog.grants.terrain",
    "catalog.grants.objects",
];

/// The report as the CLI prints it.
pub fn report(observed: &Observed) -> Map {
    report_paged(observed, &Bounded)
}

/// The report with its [`SECTIONS`] listed as `pager` decides.
pub fn report_paged(observed: &Observed, pager: &dyn Pager) -> Map {
    let world = observed.world();
    let summary = observed.document.summary();
    let profile = world.profile();
    let projection = match profile.projection {
        Projection::TopDown { tile_size, .. } => Map::new()
            .with("kind", Node::Text("top_down".into()))
            .with("tile_size", tile_size),
        Projection::Isometric {
            tile_width,
            tile_height,
        } => Map::new()
            .with("kind", Node::Text("isometric".into()))
            .with("tile_width", tile_width)
            .with("tile_height", tile_height),
    };
    let profile = Map::new()
        .text("id", &summary.profile)
        .text("version", &summary.profile_version)
        .with("projection", projection)
        .paged(
            pager,
            "profile.render_layers",
            "render_layers",
            &profile.render_layers,
            MAXIMUM_RENDER_LAYERS,
            |layer| Node::Text(layer.clone()),
        )
        .ids(
            "ground_layers",
            summary.ground_layers.iter().map(String::as_str),
        )
        .optional_text("terrain_layer", summary.terrain_layer.as_deref())
        .paged(
            pager,
            "profile.terrains",
            "terrains",
            &summary.terrains,
            MAXIMUM_TERRAINS,
            |terrain| Node::Text(terrain.clone()),
        )
        .with(
            "layer_height",
            profile.layer_height.map_or(Node::Null, Node::from),
        );
    // Only when the profile has movement limits, reported as stored. World's
    // reference rule (FORMAT.md section 5.1) gives their meaning; the
    // desktop's height tint marks edges by it, and this report judges none.
    let profile = match world.profile().movement {
        Some(movement) => profile.with(
            "movement",
            Map::new()
                .with("max_step", movement.max_step)
                .with("fall_unit", movement.fall_unit),
        ),
        None => profile,
    };
    // Built in the order the report lists them, so a pager that spends a
    // byte budget spends it in report order: the planes, then the catalog.
    let report = observed
        .header(FORMAT)
        .with("profile", profile)
        .count("definitions", world.definitions().len())
        .count("plane_count", world.planes().len())
        .paged(
            pager,
            "planes",
            "planes",
            world.planes().values(),
            MAXIMUM_PLANES,
            |plane| plane_node(plane).into(),
        );
    let mut catalog = observed.catalog_status(true);
    if let Some(loaded) = observed.catalog() {
        catalog = catalog_members(catalog, world, loaded, pager);
    }
    report.with("catalog", catalog)
}

/// One plane: its definition, what it holds and, per spatial layer, its
/// chunks and the tiles they cover.
fn plane_node(plane: &Plane) -> Map {
    let (mut placed, mut carried, mut portals) = (0usize, 0usize, 0usize);
    for chunk in plane.chunks.values() {
        placed += chunk.objects.len();
        for object in chunk.depth_first() {
            if object.at.is_none() {
                carried += 1;
            }
            if object.portal.is_some() {
                portals += 1;
            }
        }
    }
    // Chunk keys are sorted by layer, then chunk x and y.
    let mut layers: Vec<(i32, usize, [i64; 4])> = Vec::new();
    for &(layer, cx, cy) in plane.chunks.keys() {
        match layers.last_mut() {
            Some((last, count, extent)) if *last == layer => {
                *count += 1;
                extent[0] = extent[0].min(cx);
                extent[1] = extent[1].min(cy);
                extent[2] = extent[2].max(cx);
                extent[3] = extent[3].max(cy);
            }
            _ => layers.push((layer, 1, [cx, cy, cx, cy])),
        }
    }
    let size = i64::from(plane.chunk_size);
    Map::new()
        .text("id", &plane.id)
        .optional_text("title", plane.title.as_deref())
        .text("kind", plane.kind.as_str())
        .with("chunk_size", plane.chunk_size)
        .optional_text("default_zone", plane.default_zone.as_deref())
        .count("zones", plane.zones.len())
        .count("anchors", plane.anchors.len())
        .count("stairwells", plane.stairwells.len())
        .count("chunks", plane.chunks.len())
        .count("objects", placed)
        .count("carried", carried)
        .count("portals", portals)
        .bounded(
            "layers",
            layers,
            MAXIMUM_LAYERS,
            |(layer, chunks, [min_x, min_y, max_x, max_y])| {
                Map::new()
                    .with("layer", layer)
                    .count("chunks", chunks)
                    .with("bounds", tile_bounds(size, [min_x, min_y, max_x, max_y]))
                    .into()
            },
        )
}

/// The tiles chunks `min..=max` cover, as `[x, y, width, height]`, or null
/// when that does not fit in 64 bits.
fn tile_bounds(size: i64, [min_x, min_y, max_x, max_y]: [i64; 4]) -> Node {
    let span = |min: i64, max: i64| max.checked_sub(min)?.checked_add(1)?.checked_mul(size);
    let bounds = (|| {
        Some([
            min_x.checked_mul(size)?,
            min_y.checked_mul(size)?,
            span(min_x, max_x)?,
            span(min_y, max_y)?,
        ])
    })();
    bounds.map_or(Node::Null, |bounds| {
        Node::List(bounds.map(Node::Integer).to_vec())
    })
}

/// The catalog's counts, the zones its view shows and everything it
/// grants.
fn catalog_members(catalog: Map, world: &World, loaded: &PreviewCatalog, pager: &dyn Pager) -> Map {
    let editing = loaded.editing();
    let view_zones = zones::view_zones(world, loaded);
    let counts = zones::tile_counts(view_zones.iter().map(|(_, zone)| *zone));
    // `view_zones` comes before `grants` in the report, so it is built
    // first.
    let catalog = catalog
        .count("view_tiles_with_zone", view_zones.len())
        .paged(
            pager,
            "catalog.view_zones",
            "view_zones",
            counts,
            MAXIMUM_VIEW_ZONES,
            |(zone, tiles)| Map::new().text("id", zone).count("tiles", tiles).into(),
        )
        .count("prototypes", loaded.prototypes().count())
        .count("resources", loaded.resource_count());
    let grants = Map::new()
        .paged(
            pager,
            "catalog.grants.movable_uids",
            "movable_uids",
            &editing.movable_uids,
            MAXIMUM_GRANTS,
            |uid| Node::Text(uid.clone()),
        )
        .paged(
            pager,
            "catalog.grants.fields",
            "fields",
            &editing.fields,
            MAXIMUM_GRANTS,
            |(uid, field)| Map::new().text("uid", uid).text("field", field).into(),
        )
        .paged(
            pager,
            "catalog.grants.terrain",
            "terrain",
            &editing.terrain,
            MAXIMUM_GRANTS,
            |(grid, values)| {
                let row = Map::new().text("grid", grid).bounded(
                    "values",
                    values,
                    MAXIMUM_GRANTS,
                    |value| Node::Text(value.clone()),
                );
                // Only a grid that grants erasing has the member, so the
                // report of every other catalog is unchanged.
                if editing.terrain_erase.contains(grid) {
                    row.with("erase", true)
                } else {
                    row
                }
                .into()
            },
        )
        .paged(
            pager,
            "catalog.grants.objects",
            "objects",
            &editing.objects,
            MAXIMUM_GRANTS,
            |(proto, grant)| {
                Map::new()
                    .text("proto", proto)
                    .text("layer", &grant.layer)
                    .bounded("fields", &grant.fields, MAXIMUM_FIELDS, |field| {
                        Node::Text(field.clone())
                    })
                    .bounded("defaults", &grant.defaults, MAXIMUM_FIELDS, |(name, _)| {
                        Node::Text(name.clone())
                    })
                    .with("portal", grant.portal)
                    .into()
            },
        )
        .with(
            "zones",
            Map::new()
                .with("paint", editing.zones.paint)
                .with("manage", editing.zones.manage),
        )
        .with("anchors", Map::new().with("edit", editing.anchors.edit));
    catalog.with("grants", grants)
}
