// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! `lint`: the editor's own findings about a world that loads. World's
//! diagnostics come with a world that does not load (see
//! [`crate::world::load_failure`]); everything here is computed by the
//! editor's existing checks and the shared renderer's own compile, with no
//! analysis of its own. Reachability is deliberately left out: World's
//! movement rule judges steps and falls, not where anything can stand or go.
use crate::limits::MAXIMUM_FINDINGS;
use crate::node::{Bounded, Map, Node, Pager};
use crate::world::{Catalog, Observed};
use std::collections::BTreeSet;
use tilewright_editor_preview::{AnimationOf, BendLimit, HeightGrant, LARGEST_ZOOM, PreviewLimits};
use tilewright_editor_ui::{anchors, portals, zones};
use tilewright_source::World;

pub const FORMAT: &str = "tilewright.editor-lint/1";

/// How much a finding matters. Only errors change the exit code.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Severity {
    /// The desktop editor's editing entry point (`prototype`, started by
    /// the provisioning helper) cannot open or show the world as it is.
    /// `open ROOT` and these read-only commands only need World to load it.
    Error,
    /// Probably a mistake, but the editing entry point opens the world.
    Warning,
    /// Worth knowing; nothing is wrong.
    Info,
}

impl Severity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

/// One finding: a stable code, a severity, where, and a message this
/// editor wrote. `detail` is text from elsewhere (a loader message), kept
/// apart from the message because it may quote world text.
#[derive(Clone)]
pub struct Finding {
    pub code: &'static str,
    pub severity: Severity,
    pub location: Map,
    pub message: String,
    pub detail: Option<String>,
}

impl Finding {
    fn node(&self) -> Node {
        Map::new()
            .with("code", Node::Text(self.code.into()))
            .with("severity", Node::Text(self.severity.as_str().into()))
            .with("location", self.location.clone())
            .text("message", &self.message)
            .optional_text("detail", self.detail.as_deref())
            .into()
    }
}

/// The finding for a world the editing entry point's load budget refuses,
/// with the World diagnostic codes it refused with. Its text is all this
/// editor's: the budget's numbers, never world text.
fn over_budget(codes: &[&'static str]) -> Finding {
    let budget = tilewright_editor_document::prototype_load_options();
    Finding {
        code: "world.over_editor_budget",
        severity: Severity::Error,
        location: Map::new().ids("codes", codes.iter().copied()),
        message: format!(
            "The editing entry point (prototype) refuses this world: its load budget is {} files, {} directory entries and {} bytes, and per document {} bytes, {} values and {} array items.",
            budget.maximum_files,
            budget.maximum_entries,
            budget.maximum_total_bytes,
            budget.limits.max_input_bytes,
            budget.limits.max_values,
            budget.limits.max_array_items,
        ),
        detail: None,
    }
}

/// The finding for a catalog with `resources` project-art resources, if
/// any. Its text is all this editor's: a count, never world text.
fn project_art(resources: usize) -> Option<Finding> {
    (resources > 0).then(|| Finding {
        code: "catalog.project_art",
        severity: Severity::Info,
        location: Map::new().text("path", "preview.jsonc"),
        message: format!(
            "The editor catalog has {resources} resource(s) with the license project: the project's own art, under its own license. Every image the editor makes of this world (evidence frames, render files and MCP render images) carries a visible mark, and its record a project_art member; check the art's license before sharing them."
        ),
        detail: None,
    })
}

/// Most broken art files the `catalog.broken_art` finding lists.
const LISTED_BROKEN_ART: usize = 8;

/// The finding for catalog art that cannot be used, checked file by file
/// whatever any view draws (ADR 0021): a warning, since the editor draws
/// placeholder art for it. Its text is all this editor's; the first
/// [`LISTED_BROKEN_ART`] paths, in byte order, and their reasons are in its
/// location.
fn broken_art(
    broken: &[tilewright_editor_preview::loader::BrokenArt],
    resources: usize,
) -> Option<Finding> {
    (!broken.is_empty()).then(|| {
        let files: Vec<Node> = broken
            .iter()
            .take(LISTED_BROKEN_ART)
            .map(|art| {
                Map::new()
                    .text("path", &art.path)
                    .text("reason", &art.reason)
                    .into()
            })
            .collect();
        Finding {
            code: "catalog.broken_art",
            severity: Severity::Warning,
            location: Map::new()
                .text("path", "preview.jsonc")
                .with("files", Node::List(files)),
            message: format!(
                "{} of the catalog's {resources} art files cannot be used: missing, unreadable, or not matching their entries. The editor draws placeholder art for them; the first {} are listed.",
                broken.len(),
                broken.len().min(LISTED_BROKEN_ART)
            ),
            detail: None,
        }
    })
}

/// Most prototypes the `catalog.oversized_art` finding lists.
const LISTED_OVERSIZED: usize = 8;

/// The finding for standing art drawn wider or taller than the renderer's
/// largest quad at the editor's largest zoom ([`LARGEST_ZOOM`]): every view
/// that draws it at that zoom fails (ADR 0021). Catalog load refuses art
/// that is too large at zoom 1. Prototype ids are in its location.
///
/// [`LARGEST_ZOOM`]: tilewright_editor_preview::LARGEST_ZOOM
fn oversized_art(catalog: &tilewright_editor_preview::PreviewCatalog) -> Option<Finding> {
    let zoom = f64::from(tilewright_editor_preview::LARGEST_ZOOM);
    let limit = tilewright_editor_preview::PreviewCatalog::maximum_span(PreviewLimits::default());
    let over: Vec<&str> = catalog
        .standing_sides()
        .filter(|(_, side)| side * zoom > limit)
        .map(|(proto, _)| proto)
        .collect();
    (!over.is_empty()).then(|| Finding {
        code: "catalog.oversized_art",
        severity: Severity::Warning,
        location: Map::new().text("path", "preview.jsonc").ids(
            "prototypes",
            over.iter().copied().take(LISTED_OVERSIZED),
        ),
        message: format!(
            "{} standing prototype(s) are drawn more than {limit} pixels a side at zoom {zoom} (the art's larger side times its scale times the zoom), so a view that draws them cannot be shown at that zoom; the first {} are listed.",
            over.len(),
            over.len().min(LISTED_OVERSIZED)
        ),
        detail: None,
    })
}

/// The finding for prototypes whose `facing` turns with the view while
/// some value of its `order` has no art (ADR 0022): an object turned onto
/// that value draws the prototype's default art in a turned view.
/// Prototype ids are in its location; the message has counts only.
fn unmapped_facings(catalog: &tilewright_editor_preview::PreviewCatalog) -> Option<Finding> {
    let found: Vec<&str> = catalog
        .prototypes()
        .map(|(proto, _, _)| proto)
        .filter(|proto| {
            catalog
                .facing(proto)
                .is_some_and(|member| !member.unmapped_in_order().is_empty())
        })
        .collect();
    (!found.is_empty()).then(|| Finding {
        code: "catalog.facing_unmapped",
        severity: Severity::Warning,
        location: Map::new()
            .text("path", "preview.jsonc")
            .ids("prototypes", found.iter().copied().take(LISTED_OVERSIZED)),
        message: format!(
            "{} prototype(s) have a facing order that turns with the view but values in it without art, so a turned view draws their default art there; the first {} are listed.",
            found.len(),
            found.len().min(LISTED_OVERSIZED)
        ),
        detail: None,
    })
}

/// The finding for prototypes some of whose World variants have no art of
/// their own in the catalog (ADR 0025), so the preview draws them alike.
/// Prototype ids are in its location; the message has counts only.
fn unmapped_variants(
    world: &World,
    catalog: &tilewright_editor_preview::PreviewCatalog,
) -> Option<Finding> {
    let found: Vec<&str> = catalog
        .prototypes()
        .map(|(proto, _, _)| proto)
        .filter(|proto| {
            let art = catalog.variant_art(proto);
            world.variants(proto).is_some_and(|variants| {
                let mut ids = variants.variants().keys();
                // A facing's art follows the variant's fields instead.
                catalog.facing(proto).is_none()
                    && ids.any(|id| !art.is_some_and(|art| art.has_art(id)))
            })
        })
        .collect();
    (!found.is_empty()).then(|| Finding {
        code: "catalog.variant_unmapped",
        severity: Severity::Warning,
        location: Map::new()
            .text("path", "preview.jsonc")
            .ids("prototypes", found.iter().copied().take(LISTED_OVERSIZED)),
        message: format!(
            "{} prototype(s) have variants without art of their own (the entry's variants member), so the preview draws those with the prototype's default art; the first {} are listed.",
            found.len(),
            found.len().min(LISTED_OVERSIZED)
        ),
        detail: None,
    })
}

/// Where an animation is in the catalog, for a finding's location: the
/// prototype, and the facing value or variant when the animation is one's.
fn animation_location(proto: &str, of: AnimationOf<'_>) -> Map {
    let location = Map::new()
        .text("path", "preview.jsonc")
        .text("prototype", proto)
        .optional_text(
            "facing",
            match of {
                AnimationOf::Facing(value) => Some(value),
                _ => None,
            },
        );
    match of {
        AnimationOf::Variant(variant) => location.text("variant", variant),
        _ => location,
    }
}

/// The findings for animations with a broken frame (ADR 0023): one per
/// animation, naming its entry and its first frame whose art cannot be
/// used. A view draws the object as broken placeholder art, still.
/// `catalog.broken_art` lists the files themselves.
fn broken_frames<'a>(
    catalog: &'a tilewright_editor_preview::PreviewCatalog,
    broken: &'a [tilewright_editor_preview::loader::BrokenArt],
) -> impl Iterator<Item = Finding> + 'a {
    let broken: BTreeSet<&str> = broken.iter().map(|art| art.path.as_str()).collect();
    catalog
        .animations()
        .filter_map(move |(proto, of, animation)| {
            let (index, frame) = animation.frames.iter().enumerate().find(|(_, frame)| {
                catalog
                    .resource_path(&frame.resource)
                    .is_some_and(|path| broken.contains(path))
            })?;
            Some(Finding {
                code: "catalog.animation_frame_broken",
                severity: Severity::Warning,
                location: animation_location(proto, of)
                    .count("frame", index)
                    .text("resource", &frame.resource),
                message: format!(
                    "Frame {index} of this animation of {} frame(s) has art that cannot be used, so objects that draw it are drawn with placeholder art, unanimated; catalog.broken_art lists the file.",
                    animation.frames.len()
                ),
                detail: None,
            })
        })
}

/// The findings for animations of several frames that none gives a
/// duration (ADR 0023): only their first frame ever shows. Probably a
/// missing `millis`; a one-frame animation is a still by design.
fn still_animations(
    catalog: &tilewright_editor_preview::PreviewCatalog,
) -> impl Iterator<Item = Finding> + '_ {
    catalog
        .animations()
        .filter(|(_, _, animation)| animation.frames.len() > 1 && !animation.moves())
        .map(|(proto, of, animation)| Finding {
            code: "catalog.animation_still",
            severity: Severity::Warning,
            location: animation_location(proto, of).count("frame", 1),
            message: format!(
                "This animation lists {} frames but none has a duration (millis), so only frame 0 ever shows; frames from 1 on never do.",
                animation.frames.len()
            ),
            detail: None,
        })
}

/// The finding for a catalog whose height grant lets neighbouring heights
/// lie further apart than its ground art can be bent over at the largest
/// zoom ([`tilewright_editor_preview::bend_limit`]), if it does. Its text
/// is all this editor's: numbers, never world text; the resources' ids are
/// in its location.
fn undrawable_heights(observed: &Observed) -> Option<Finding> {
    let Catalog::Loaded(loaded) = &observed.catalog else {
        return None;
    };
    let (catalog, resources) = &**loaded;
    let grant = catalog.editing().heights?;
    // Tiles without a height have 0, so 0 is always one of the heights.
    let low = grant.min.min(0);
    let high = grant.max.max(0);
    let difference = high.abs_diff(low);
    let limit = tilewright_editor_preview::bend_limit(
        observed.world(),
        catalog,
        resources,
        difference,
        PreviewLimits::default(),
    )?;
    Some(Finding {
        code: "catalog.heights_undrawable",
        severity: Severity::Warning,
        location: Map::new()
            .text("path", "preview.jsonc")
            .ids("resources", limit.resources.iter().map(String::as_str)),
        message: undrawable_message(grant, difference, &limit),
        detail: None,
    })
}

/// The findings for catalog stamps (`editing.stamps`) that can never be
/// put down whole. The desktop anchors a stamp on a clicked tile of the
/// view, and refuses it when any object lands outside the view, so a stamp
/// fits only when one tile of the view can anchor it with every object
/// inside: on each axis of size `s`, its offsets from `lo` to `hi` need
/// `hi - lo + 1 <= s`, `lo >= -(s - 1)` and `hi <= s - 1`, in the layout as
/// listed or turned a quarter turn (which swaps the axes; a further turn or
/// a mirror only negates an axis, which keeps the three conditions). Their
/// text is all this editor's: the stamp's name, a catalog identifier, is in
/// the location.
fn unplaceable_stamps(
    catalog: &tilewright_editor_preview::PreviewCatalog,
) -> impl Iterator<Item = Finding> + '_ {
    let (_, _, [_, _, width, height]) = catalog.view();
    catalog
        .editing()
        .stamps
        .iter()
        .filter_map(move |(name, stamp)| {
            let range = |axis: usize| {
                let values = stamp.objects.iter().map(|object| object.offset[axis]);
                Some((values.clone().min()?, values.max()?))
            };
            let (across, down) = (range(0)?, range(1)?);
            let fits = |(lo, hi): (i64, i64), size: i64| {
                hi - lo < size && lo > -size && hi < size
            };
            let placeable = (fits(across, width) && fits(down, height))
                || (fits(down, width) && fits(across, height));
            (!placeable).then(|| Finding {
                code: "catalog.stamp_unplaceable",
                severity: Severity::Warning,
                location: Map::new().text("path", "preview.jsonc").text("stamp", name),
                message: format!(
                    "No tile of the {width} x {height} view can anchor the stamp with every object inside the view, in any turn: its offsets run from {} to {} across and from {} to {} down, so it can never be placed whole.",
                    across.0, across.1, down.0, down.1
                ),
                detail: None,
            })
        })
}

/// The message, at most 256 characters with any numbers the catalog can
/// hold, so that it is never clipped.
fn undrawable_message(grant: HeightGrant, difference: u32, limit: &BendLimit) -> String {
    let BendLimit {
        largest_difference: largest,
        zoom,
        width,
        height,
        ..
    } = *limit;
    let art = if limit.resources.is_empty() {
        "the tile-picking art".to_owned()
    } else {
        format!("{width} x {height} ground art")
    };
    // The zoom rounded down to hundredths: the verdict that ranges within
    // the limit bend holds at every lower zoom. Art too large to draw flat
    // at the largest zoom is judged at the largest at which it draws flat,
    // just above the rounded value.
    #[allow(clippy::float_cmp)]
    let (at, shown) = if zoom == LARGEST_ZOOM {
        (format!("at zoom {zoom} (the largest)"), format!("{zoom}"))
    } else {
        let down = (f64::from(zoom) * 100.0).floor() / 100.0;
        let shown = format!("{down:.2}");
        let near = if down == f64::from(zoom) {
            "at"
        } else {
            "just above"
        };
        (
            format!("{near} zoom {shown} (its largest flat zoom)"),
            shown,
        )
    };
    let head = format!(
        "Heights {} to {} (and 0) can differ by {difference}, but {at} the preview cannot bend {art} over more than {largest}.",
        grant.min, grant.max,
    );
    if largest == 0 {
        return format!("{head} No height range bends there.");
    }
    // An example range as near the grant as it can be: as wide as is safe,
    // with 0 in it.
    let largest = i32::try_from(largest).unwrap_or(i32::MAX);
    let mut from = grant.min.min(0).max(-(largest / 2));
    let mut to = from + largest;
    if to > grant.max.max(0) {
        to = grant.max.max(0);
        from = to - largest;
    }
    format!(
        "{head} Per tile, {from} to {to} bends up to zoom {shown}; a whole view can exceed the frame budget."
    )
}

/// A preview diagnostic's lint severity: placeholder art draws, but the
/// catalog is probably missing entries, ground objects with a `z` draw
/// without it (ADR 0021), and objects whose facing (ADR 0022) or variant
/// (ADR 0025) has no art draw their prototype's default art; the others are
/// notes.
fn preview_severity(code: &str) -> Severity {
    if code == "preview.placeholder-art"
        || code == "preview.ground-z-ignored"
        || code == "preview.facing-default"
        || code == "preview.variant-default"
    {
        Severity::Warning
    } else {
        Severity::Info
    }
}

/// The findings of the view the desktop editor opens, prepared as it
/// prepares it: the preview's notes and placeholder art, or why it cannot
/// be prepared. The view's broken art is left to `catalog.broken_art`,
/// which covers every resource.
fn view_findings(
    observed: &Observed,
    catalog: &tilewright_editor_preview::PreviewCatalog,
    resources: &tilewright_editor_preview::ReadyResources,
) -> Vec<Finding> {
    let world = observed.world();
    let (plane, layer, _) = catalog.view();
    let view = || Map::new().text("plane", plane).with("layer", layer);
    let spec = catalog.default_view(world, 1280, 800, 1);
    match tilewright_editor_preview::loader::prepare_view(
        observed.document.source(),
        world,
        catalog,
        resources,
        &spec,
        PreviewLimits::default(),
    ) {
        Ok(prepared) => prepared
            .diagnostics
            .into_iter()
            .filter(|diagnostic| diagnostic.code != "preview.broken-art")
            .map(|diagnostic| Finding {
                code: diagnostic.code,
                severity: preview_severity(diagnostic.code),
                location: view(),
                message: diagnostic.message,
                detail: None,
            })
            .collect(),
        Err(error) => vec![Finding {
            code: "preview.unprepared",
            severity: Severity::Error,
            location: view(),
            message: "The catalog's view cannot be prepared for display, so the desktop editor's editing entry point cannot open this world.".into(),
            detail: Some(error.to_string()),
        }],
    }
}

/// Every finding about `observed`, in a fixed order: the catalog, the
/// prepared view, portals in World order, then anchors and zones by plane
/// and id.
pub fn findings(observed: &Observed) -> Vec<Finding> {
    let world = observed.world();
    let mut found = Vec::new();
    if let Some(codes) = &observed.over_editor_budget {
        found.push(over_budget(codes));
    }
    match &observed.catalog {
        Catalog::Absent => found.push(Finding {
            code: "catalog.absent",
            severity: Severity::Error,
            location: Map::new().text("path", "preview.jsonc"),
            message: "The world has no editor catalog, so the desktop editor's editing entry point cannot open it; open and the read-only commands still read it.".into(),
            detail: None,
        }),
        Catalog::Invalid(problem) => found.push(Finding {
            code: "catalog.invalid",
            severity: Severity::Error,
            location: Map::new().text("path", "preview.jsonc"),
            message:
                "The editor catalog does not load, so the editing entry point cannot open this world."
                    .into(),
            detail: Some(problem.clone()),
        }),
        Catalog::Loaded(loaded) => {
            let (catalog, resources) = &**loaded;
            found.extend(project_art(catalog.project_art_resources()));
            found.extend(broken_art(observed.broken_art(), catalog.resource_count()));
            found.extend(undrawable_heights(observed));
            found.extend(unplaceable_stamps(catalog));
            found.extend(oversized_art(catalog));
            found.extend(unmapped_facings(catalog));
            found.extend(unmapped_variants(world, catalog));
            found.extend(broken_frames(catalog, observed.broken_art()));
            found.extend(still_animations(catalog));
            found.extend(view_findings(observed, catalog, resources));
        }
    }
    portal_findings(observed, &mut found);
    let holders = anchors::portals(world);
    let named: BTreeSet<(&str, &str)> = holders
        .iter()
        .filter_map(|holder| match holder.target {
            anchors::Target::Anchor { plane, anchor } => Some((plane, anchor)),
            anchors::Target::Location { .. } => None,
        })
        .collect();
    for (plane_id, plane) in world.planes() {
        for (id, anchor) in &plane.anchors {
            if !named.contains(&(plane_id.as_str(), id.as_str())) {
                found.push(Finding {
                    code: "anchor.unreferenced",
                    severity: Severity::Info,
                    location: Map::new()
                        .text("plane", plane_id)
                        .text("anchor", id)
                        .with("layer", anchor.layer)
                        .with("at", anchor.at),
                    message: "No portal names this anchor; scripts or saves outside the world may still use its id.".into(),
                    detail: None,
                });
            }
        }
    }
    for (plane_id, plane) in world.planes() {
        for zone in zones::unused_zones(plane) {
            found.push(Finding {
                code: "zone.unused",
                severity: Severity::Info,
                location: Map::new().text("plane", plane_id).text("zone", zone),
                message: "No tile, chunk palette or child zone uses this zone and it is not the plane's default zone, so it could be deleted.".into(),
                detail: None,
            });
        }
    }
    found
}

/// The change notes' warnings about where each portal leads
/// ([`portals::check_target`]), for every portal in the world.
fn portal_findings(observed: &Observed, found: &mut Vec<Finding>) {
    let world = observed.world();
    let catalog = observed.catalog();
    let grid = catalog.map_or_else(
        || world.profile().ground_layers.first().map(String::as_str),
        |catalog| portals::pick_grid(world, catalog),
    );
    for holder in anchors::portals(world) {
        let check = portals::check_target(world, grid, None, &holder);
        let location = || holder_location(world, &holder);
        if check.own_tile {
            found.push(Finding {
                code: "portal.target_own_tile",
                severity: Severity::Warning,
                location: location(),
                message: "The portal leads to the tile its object stands on.".into(),
                detail: None,
            });
        }
        let Some(target) = check.location else {
            continue;
        };
        if target.missing_chunk {
            found.push(Finding {
                code: "portal.target_no_chunk",
                severity: Severity::Warning,
                location: location(),
                message: "The portal's location target is in a map chunk that does not exist; World does not check portal targets.".into(),
                detail: None,
            });
        }
        if let Some(grid) = target.missing_ground {
            found.push(Finding {
                code: "portal.target_no_ground",
                severity: Severity::Warning,
                location: location().text("grid", grid),
                message: "The portal's location target has no ground on the pick grid; World does not check portal targets.".into(),
                detail: None,
            });
        }
    }
}

/// Where a portal's object is: its chunk's path, plane, layer, tile, uid,
/// and whether it is carried in an inventory.
fn holder_location(world: &World, holder: &anchors::PortalHolder<'_>) -> Map {
    let path = world.planes().get(holder.plane).and_then(|plane| {
        let size = i64::from(plane.chunk_size.max(1));
        let [x, y] = holder.tile?;
        plane
            .chunks
            .get(&(holder.layer, x.div_euclid(size), y.div_euclid(size)))
            .map(|chunk| chunk.path.as_str())
    });
    Map::new()
        .optional_text("path", path)
        .text("plane", holder.plane)
        .with("layer", holder.layer)
        .with("tile", holder.tile.map_or(Node::Null, Node::from))
        .optional_text("uid", holder.uid)
        .with("carried", holder.depth > 0)
}

/// The pageable lists of the report, by their path in it.
pub const SECTIONS: [&str; 1] = ["findings"];

/// The lint report as the CLI prints it, and whether it has an error.
pub fn report(observed: &Observed) -> (Map, bool) {
    report_paged(observed, &findings(observed), &Bounded)
}

/// The lint report of `found`, the [`findings`] about `observed`, with
/// its [`SECTIONS`] listed as `pager` decides, and whether it has an
/// error.
pub fn report_paged(observed: &Observed, found: &[Finding], pager: &dyn Pager) -> (Map, bool) {
    let count = |severity: Severity| {
        found
            .iter()
            .filter(|finding| finding.severity == severity)
            .count()
    };
    let errors = count(Severity::Error);
    let counts = Map::new()
        .count("error", errors)
        .count("warning", count(Severity::Warning))
        .count("info", count(Severity::Info));
    (
        observed
            .header(FORMAT)
            .with("catalog", observed.catalog_status(false))
            .with("counts", counts)
            .paged(
                pager,
                "findings",
                "findings",
                found,
                MAXIMUM_FINDINGS,
                Finding::node,
            ),
        errors > 0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::MAXIMUM_TEXT_CHARACTERS;

    #[test]
    fn the_heights_message_is_never_clipped() {
        // The longest numbers a catalog and its art can give.
        let limit = |resources: Vec<String>, largest, zoom| BendLimit {
            largest_difference: largest,
            zoom,
            width: 8192,
            height: 8192,
            diamond: [8192, 8192],
            resources,
        };
        let grant = HeightGrant {
            min: -1024,
            max: -1023,
        };
        for largest in [0, 1, 1023, 2047] {
            // Art is at most 8,192 pixels on a side, so it draws flat from zoom
            // 8,191 / 8,192 (a few steps below at most).
            for zoom in [LARGEST_ZOOM, 7.999_023, 7.5, 0.999_877_9, 0.999_871_9] {
                for resources in [Vec::new(), vec!["art".to_owned()]] {
                    let message = undrawable_message(grant, 2048, &limit(resources, largest, zoom));
                    assert!(
                        message.chars().count() <= MAXIMUM_TEXT_CHARACTERS,
                        "{}: {message}",
                        message.chars().count()
                    );
                }
            }
        }
    }

    #[test]
    fn a_limit_of_0_offers_no_range() {
        let limit = BendLimit {
            largest_difference: 0,
            zoom: LARGEST_ZOOM,
            width: 100,
            height: 300,
            diamond: [3, 2],
            resources: vec!["art".to_owned()],
        };
        let message = undrawable_message(HeightGrant { min: 0, max: 1 }, 1, &limit);
        let mut lower = limit.clone();
        lower.zoom = 7.446_363_4;
        lower.largest_difference = 11;
        assert_eq!(
            undrawable_message(HeightGrant { min: 0, max: 20 }, 20, &lower),
            "Heights 0 to 20 (and 0) can differ by 20, but just above zoom 7.44 (its largest flat zoom) the preview cannot bend 100 x 300 ground art over more than 11. Per tile, 0 to 11 bends up to zoom 7.44; a whole view can exceed the frame budget."
        );
        lower.zoom = 7.5;
        assert!(
            undrawable_message(HeightGrant { min: 0, max: 20 }, 20, &lower)
                .contains("but at zoom 7.50 (its largest flat zoom)")
        );
        assert_eq!(
            message,
            "Heights 0 to 1 (and 0) can differ by 1, but at zoom 8 (the largest) the preview cannot bend 100 x 300 ground art over more than 0. No height range bends there."
        );
    }
}
