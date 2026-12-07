// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A styled road: what an [`Action::DrawRoad`](crate::Action::DrawRoad)
//! writes, one transaction from its recorded points and a road style the
//! catalog names (`editing.road_styles`; `decisions/0019-draw-road.md`;
//! `docs/ENGINE.md`, "Draw road").
//!
//! The rules are part of what a recorded `draw_road` step means, so they
//! are frozen here for that kind:
//!
//! - **The centre** is the corridor of the points with the road's radius
//!   (the style's when the road records none), and **the bank** is the
//!   ring of the style's bank width around it: the corridor of radius +
//!   width minus the centre ([`corridor::band`]), both clipped to the
//!   active view. More than [`corridor::MAXIMUM_CORRIDOR_CELLS`] cells
//!   for centre and bank together refuse the road whole.
//! - **Painting.** Each centre cell gets the style's centre value, or the
//!   value its palette draws for the cell from the road's seed
//!   ([`crate::scatter::value`]); each bank cell likewise from the bank.
//!   Centre and bank do not overlap, so one seed drives both. Cells that
//!   already hold their value are left out, and with `by_terrain`, as for
//!   a brush stroke (`crate::by_terrain`), so are cells whose value is
//!   of the terrain whose first prototype the cell would get.
//! - **The grade** of a centre cell comes from the segments between
//!   consecutive points, each an [`Axis`] from its first point to its
//!   second, with the heights recorded at both: the last segment (in
//!   order) whose slab holds the cell gives it [`Axis::height`]. A cell no
//!   slab holds, in a segment's own corridor and beside an inner point (a
//!   turn's outer corner), takes that point's height (the clamped
//!   position). Cells past the first and the last point are left out, so a
//!   continued road never rewrites the previous road's end.
//! - **Heights.** With `"grade"` each graded cell becomes its grade. With
//!   `{"carve": depth}` the recorded heights are the bed itself (owner,
//!   2026-12-06): each graded cell becomes `min(height, grade)`, lowered to
//!   the bed where the ground is above it and left as it is otherwise, so a
//!   carve never raises a cell. The depth is only a client's hint for where
//!   to put a new bed below the ground; the engine reads it only to know
//!   that the style carves. Cells already at their height, and cells of
//!   chunks that do not exist, are left out. The bank's heights are never
//!   touched.
//! - **Walls.** With the style's `walls`, pieces along the road's centre
//!   line, one per tile of its 4-connected line that does not already hold
//!   one of the style's pieces, each the table's prototype for its sides
//!   mask ([`crate::walls`], `decisions/0020-road-walls.md`); and existing
//!   pieces of the style at or beside the line's two ends whose mask the
//!   new wall changes are re-oriented in place, in the active view only
//!   (one outside it is read for joining but never written).
//! - **One transaction:** the ground `terrain.set` on the style's grid
//!   (when a cell changes), then the `height` `terrain.set` (when a height
//!   changes), each cell expecting its committed value, then one
//!   `object.insert` per wall piece, in the wall plan's order, each with a
//!   new uid the session draws, then the `set`s that re-orient pieces.
use std::collections::BTreeMap;
use tilewright_editor_preview::{
    HeightGrant, Palette, PreviewCatalog, RoadHeights, RoadPaint, RoadStyle, RoadWalls,
};
use tilewright_source::{Movement, World};

use crate::corridor::{self, Axis};
use crate::sculpt::{HeightChange, granted, located, stacks};
use crate::session::refusal::refuse;
use crate::walls::WallPlan;
use crate::{RefusalCode, SessionError};

/// Most points one road records: the desktop road's own bound
/// ([`crate::road::MAXIMUM_ROAD_POINTS`]).
pub const MAXIMUM_ROAD_POINTS: usize = crate::road::MAXIMUM_ROAD_POINTS;

/// Most tiles of a road's line: the Bresenham tiles of all its segments
/// together, each joint counted once (`1 + Σ steps`). The longest
/// straight line across a view of 4,096 tiles has 4,096, and the bound
/// keeps every pass over the road's segments (the band and the grade)
/// proportional to it, whatever the number of points.
pub const MAXIMUM_ROAD_LINE_TILES: u128 = 4096;

/// The largest height recorded at a point, either way: the catalog's
/// [`tilewright_editor_preview::MAXIMUM_HEIGHT`], as a ramp's end heights.
pub const MAXIMUM_ROAD_HEIGHT: i32 = crate::ramp::MAXIMUM_RAMP_HEIGHT;

/// A road as recorded: its points (2 to [`MAXIMUM_ROAD_POINTS`], no point
/// twice in a row), one height per point when its style has heights, the
/// name of its style, its radius (`None`: the style's), its seed (when the
/// style uses a palette), the slope check and matching by terrain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StyledRoad {
    pub points: Vec<[i64; 2]>,
    pub heights: Option<Vec<i32>>,
    pub style: String,
    pub radius: Option<u16>,
    pub seed: Option<u32>,
    pub check_walkable: bool,
    pub by_terrain: bool,
}

/// One ground cell a road paints: its value before and its new value.
pub type GroundChange<'a> = ([i64; 2], Option<&'a str>, &'a str);

/// What a road changes: the ground grid it paints, the ground cells and
/// the heights, each in increasing `[x, y]` order, and the wall pieces it
/// places (none for a style without walls). The pieces' uids are drawn
/// when the road is dispatched, so a plan has none. Any of the three may
/// be empty, never all.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoadPlan<'a> {
    pub grid: &'a str,
    pub ground: Vec<GroundChange<'a>>,
    pub heights: Vec<HeightChange>,
    pub walls: WallPlan<'a>,
}

/// The road's own input rules, which need no World or catalog: 2 to
/// [`MAXIMUM_ROAD_POINTS`] points, no point twice in a row, each segment
/// at most [`corridor::MAXIMUM_SEGMENT`] steps, a radius at most
/// [`corridor::MAXIMUM_RADIUS`], at most [`MAXIMUM_ROAD_LINE_TILES`]
/// tiles of line over all segments, and heights, when recorded, one per
/// point, each at most [`MAXIMUM_ROAD_HEIGHT`] either way.
///
/// # Errors
/// [`RefusalCode::InputInvalid`] for fewer than 2 points, a point twice
/// in a row, or heights not one per point; [`RefusalCode::InputBudget`]
/// past any bound, the line's total naming its count.
pub fn check(road: &StyledRoad) -> Result<(), SessionError> {
    if road.points.len() < 2 {
        return Err(refuse(
            RefusalCode::InputInvalid,
            "a road needs at least two points",
        ));
    }
    if road.points.len() > MAXIMUM_ROAD_POINTS {
        return Err(refuse(
            RefusalCode::InputBudget,
            &format!("a road has at most {MAXIMUM_ROAD_POINTS} points"),
        ));
    }
    let mut tiles = 1u128;
    for pair in road.points.windows(2) {
        if pair[0] == pair[1] {
            return Err(refuse(
                RefusalCode::InputInvalid,
                "a road never has the same point twice in a row",
            ));
        }
        // The line's own bound: input.budget past it.
        Axis::new(pair[0], pair[1])?;
        tiles += corridor::steps(pair[0], pair[1]);
    }
    if tiles > MAXIMUM_ROAD_LINE_TILES {
        return Err(refuse(
            RefusalCode::InputBudget,
            &format!(
                "the road's line covers {tiles} tiles over all its segments, more than {MAXIMUM_ROAD_LINE_TILES}; draw it as shorter roads"
            ),
        ));
    }
    if let Some(radius) = road.radius {
        corridor::check_radius(radius)?;
    }
    if let Some(heights) = &road.heights {
        if heights.len() != road.points.len() {
            return Err(refuse(
                RefusalCode::InputInvalid,
                "a road records one height per point",
            ));
        }
        if heights
            .iter()
            .any(|height| height.unsigned_abs() > MAXIMUM_ROAD_HEIGHT.unsigned_abs())
        {
            return Err(refuse(
                RefusalCode::InputBudget,
                "a road height is a height from -1024 to 1024",
            ));
        }
    }
    Ok(())
}

/// A band's paint, resolved against the catalog: a value, or a palette.
#[derive(Clone, Copy)]
enum Paint<'a> {
    Value(&'a str),
    Palette(&'a Palette),
}

impl<'a> Paint<'a> {
    /// The value this paint writes into `cell` of `layer` with `seed`.
    fn value(self, seed: u32, layer: i32, cell: [i64; 2]) -> Result<&'a str, SessionError> {
        match self {
            Self::Value(value) => Ok(value),
            Self::Palette(palette) => crate::scatter::value(palette, seed, layer, cell)
                .ok_or_else(|| refuse(RefusalCode::Internal, "empty palette")),
        }
    }
}

/// `paint` resolved against `catalog` on `grid`: a value granted there,
/// or a palette of that grid all of whose values are granted there.
/// Defensive: the catalog reader refuses a style whose grants are missing
/// and is checked again before every prepare, so a loaded style always
/// resolves.
fn resolve<'a>(
    catalog: &'a PreviewCatalog,
    grid: &str,
    paint: &'a RoadPaint,
    name: &str,
) -> Result<Paint<'a>, SessionError> {
    let editing = catalog.editing();
    let values = editing.terrain.get(grid);
    let resolved = match paint {
        RoadPaint::Value(value) => values
            .is_some_and(|values| values.contains(value))
            .then_some(Paint::Value(value)),
        RoadPaint::Palette(palette) => editing
            .palettes
            .get(palette)
            .filter(|found| {
                found.grid == grid
                    && values.is_some_and(|values| {
                        found.entries.keys().all(|value| values.contains(value))
                    })
            })
            .map(Paint::Palette),
    };
    resolved.ok_or_else(|| {
        refuse(
            RefusalCode::GrantMissing,
            &format!(
                "road style {name}: the catalog no longer grants its values on its grid (editing.terrain, editing.palettes)"
            ),
        )
    })
}

/// The style named `name`, with its centre and bank resolved.
struct Resolved<'a> {
    style: &'a RoadStyle,
    centre: Paint<'a>,
    bank: Option<(Paint<'a>, u16)>,
    grant: Option<HeightGrant>,
    walls: Option<&'a RoadWalls>,
}

/// The road style `name` of `catalog`, with every grant it needs.
///
/// # Errors
/// [`RefusalCode::GrantMissing`] for a name the catalog has no style of,
/// or a style whose values, palettes, heights or wall pieces the catalog
/// does not grant.
fn style<'a>(catalog: &'a PreviewCatalog, name: &str) -> Result<Resolved<'a>, SessionError> {
    let style = catalog.editing().road_styles.get(name).ok_or_else(|| {
        refuse(
            RefusalCode::GrantMissing,
            "the catalog has no road style of this name (editing.road_styles)",
        )
    })?;
    let centre = resolve(catalog, &style.grid, &style.center, name)?;
    let bank = style
        .bank
        .as_ref()
        .map(|bank| {
            resolve(catalog, &style.grid, &bank.paint, name).map(|paint| (paint, bank.width))
        })
        .transpose()?;
    let grant = match style.heights {
        RoadHeights::None => None,
        RoadHeights::Grade | RoadHeights::Carve(_) => Some(granted(catalog)?),
    };
    // Defensive, as for the values: the reader refuses a wall piece the
    // catalog does not grant.
    if let Some(walls) = &style.walls
        && let Some((mask, _)) = walls
            .pieces
            .iter()
            .find(|(_, proto)| !editing_grants(catalog, proto))
    {
        return Err(refuse(
            RefusalCode::GrantMissing,
            &format!(
                "road style {name}: the catalog no longer grants its wall piece for mask {mask} (editing.objects)"
            ),
        ));
    }
    Ok(Resolved {
        style,
        centre,
        bank,
        grant,
        walls: style.walls.as_ref(),
    })
}

/// Whether `catalog` grants placing objects of `proto`.
fn editing_grants(catalog: &PreviewCatalog, proto: &str) -> bool {
    catalog.editing().objects.contains_key(proto)
}

/// The cells `road` changes in `world` under `catalog`, on `plane` and
/// `layer`: what dispatching an
/// [`Action::DrawRoad`](crate::Action::DrawRoad) prepares, and what a
/// preview of it shows. A preview of a road still being drawn passes the
/// points so far with the hovered point appended.
///
/// # Errors
/// In this order: the road's own rules ([`check`]);
/// [`RefusalCode::GrantMissing`] for an unknown style; [`RefusalCode::InputInvalid`] for a seed the style needs
/// and the road lacks, or one it records for a style without a palette;
/// [`RefusalCode::InputInvalid`] for a radius of 0 on a style with walls;
/// with `by_terrain`, [`RefusalCode::InputInvalid`] when the profile's
/// transitions do not govern the style's grid; with `check_walkable`,
/// [`RefusalCode::InputInvalid`] for a style without heights and
/// [`RefusalCode::TargetUnsupported`] when the profile has no `movement`;
/// [`RefusalCode::ScopeOutsideView`] for a point outside the active view;
/// [`RefusalCode::InputInvalid`] for heights missing for a style with
/// heights, or recorded for one without; [`RefusalCode::GrantMissing`]
/// for a height outside the granted range; [`RefusalCode::InputBudget`] for more than
/// [`corridor::MAXIMUM_CORRIDOR_CELLS`] cells of centre and bank in the
/// view; [`RefusalCode::InputBudget`] for a wall of more than
/// [`crate::walls::MAXIMUM_WALL_PIECES`] pieces; with `check_walkable`,
/// [`RefusalCode::TargetUnsupported`] when
/// the graded cells are not 4-connected; [`RefusalCode::TargetUnsupported`]
/// for a height that would stack past 32 bits; with `check_walkable`,
/// [`RefusalCode::TargetUnsupported`] for a side edge between two graded
/// cells that rises more than `max_step`; [`RefusalCode::ChangeNone`]
/// when nothing would change.
#[allow(clippy::too_many_lines)]
pub fn plan<'a>(
    world: &'a World,
    catalog: &'a PreviewCatalog,
    plane: &str,
    layer: i32,
    road: &StyledRoad,
) -> Result<RoadPlan<'a>, SessionError> {
    check(road)?;
    let resolved = style(catalog, &road.style)?;
    let grid = resolved.style.grid.as_str();
    let palette = matches!(resolved.centre, Paint::Palette(_))
        || matches!(resolved.bank, Some((Paint::Palette(_), _)));
    let seed = match (palette, road.seed) {
        (true, Some(seed)) => seed,
        (false, None) => 0,
        (true, None) => {
            return Err(refuse(
                RefusalCode::InputInvalid,
                "this road style draws from a palette, so the road needs a seed",
            ));
        }
        (false, Some(_)) => {
            return Err(refuse(
                RefusalCode::InputInvalid,
                "this road style uses no palette, so the road's seed is null",
            ));
        }
    };
    if resolved.walls.is_some() && road.radius == Some(0) {
        return Err(refuse(
            RefusalCode::InputInvalid,
            "this road style has walls, so its radius is at least 1: a wall's 4-connected line leaves a radius-0 centre on diagonals",
        ));
    }
    let transitions = road
        .by_terrain
        .then(|| crate::by_terrain::transitions(world, grid))
        .transpose()?;
    let movement = if road.check_walkable {
        if resolved.grant.is_none() {
            return Err(refuse(
                RefusalCode::InputInvalid,
                "the walkable check refused: this road style changes no heights, so there is no slope to check",
            ));
        }
        Some(movement(world)?)
    } else {
        None
    };
    if !road
        .points
        .iter()
        .all(|&[x, y]| catalog.tile_in_active_view(plane, layer, x, y))
    {
        return Err(refuse(
            RefusalCode::ScopeOutsideView,
            "road refused: every point must be a tile of the active view",
        ));
    }
    let (found, base) = located(world, catalog, plane, layer, &road.points)?;
    let heights = point_heights(road, &resolved)?;
    let radius = road.radius.unwrap_or(resolved.style.radius);
    let width = resolved.bank.map_or(0, |(_, width)| width);
    let bounds = catalog.view().2;
    let (centre, bank) = corridor::band(&road.points, radius, width, bounds)?;
    let walls = match resolved.walls {
        Some(walls) => crate::walls::plan(
            world,
            plane,
            layer,
            &road.points,
            &walls.pieces,
            |[x, y]| catalog.tile_in_active_view(plane, layer, x, y),
        )?,
        None => WallPlan::default(),
    };

    // The ground.
    let index = world
        .profile()
        .ground_layers
        .iter()
        .position(|g| g == grid)
        .ok_or_else(|| refuse(RefusalCode::TargetUnknown, "unknown ground grid"))?;
    let mut painted = BTreeMap::new();
    let bands = [(centre.as_slice(), Some(resolved.centre))];
    let banked = [(bank.as_slice(), resolved.bank.map(|(paint, _)| paint))];
    for (cells, paint) in bands.into_iter().chain(banked) {
        let Some(paint) = paint else { continue };
        for &cell in cells {
            let value = paint.value(seed, layer, cell)?;
            let before = crate::fill::ground_value(world, plane, layer, index, cell)?;
            if before == Some(value) {
                continue;
            }
            if let Some(transitions) = transitions
                && let Some(terrain) = crate::by_terrain::kept_terrain(transitions, Some(value))
                && crate::by_terrain::terrain_of(transitions, before) == Some(terrain)
            {
                continue;
            }
            painted.insert(cell, (before, value));
        }
    }
    let ground: Vec<GroundChange<'a>> = painted
        .into_iter()
        .map(|(at, (before, value))| (at, before, value))
        .collect();

    // The heights.
    let mut changes = Vec::new();
    let (mut there, mut missing) = (0usize, 0usize);
    if let Some(heights) = heights {
        let graded = grade(&road.points, &heights, radius, bounds)?;
        if movement.is_some() {
            let cells: Vec<[i64; 2]> = graded.keys().copied().collect();
            if !corridor::connected(&cells) {
                return Err(refuse(
                    RefusalCode::TargetUnsupported,
                    &format!(
                        "the walkable check refused: with radius {radius} the road's graded tiles are not all joined through side neighbours, so a side step cannot cross every hop and its slope cannot be checked; use a radius of at least 1"
                    ),
                ));
            }
        }
        let mut after = BTreeMap::new();
        for (at, grade) in graded {
            let Some(before) = crate::heights::cell_height(found, layer, at[0], at[1]) else {
                missing += 1;
                continue;
            };
            let height = match resolved.style.heights {
                // The recorded heights are the bed: lower only.
                RoadHeights::Carve(_) => before.min(grade),
                RoadHeights::Grade | RoadHeights::None => grade,
            };
            if height != before {
                stacks(base, height, at, layer)?;
            }
            after.insert(at, (before, height));
        }
        if let Some(movement) = movement {
            check_slope(&after, movement)?;
        }
        there = after.values().filter(|(before, h)| before == h).count();
        changes = after
            .into_iter()
            .filter(|(_, (before, height))| before != height)
            .map(|(at, (before, height))| (at, before, height))
            .collect();
    }
    if ground.is_empty()
        && changes.is_empty()
        && walls.pieces.is_empty()
        && walls.reoriented.is_empty()
    {
        // Under a carve, a cell is left out at or below the bed.
        let settled = if matches!(resolved.style.heights, RoadHeights::Carve(_)) {
            "carved cells are already at or below the bed"
        } else {
            "graded cells are already at their height"
        };
        let walled = if resolved.walls.is_some() {
            format!(
                ", and all {} wall tiles already hold a piece of this style",
                walls.skipped
            )
        } else {
            String::new()
        };
        return Err(refuse(
            RefusalCode::ChangeNone,
            &format!(
                "road changes nothing: every covered cell already holds its value, {there} {settled} and {missing} in map chunks that do not exist{walled}"
            ),
        ));
    }
    Ok(RoadPlan {
        grid,
        ground,
        heights: changes,
        walls,
    })
}

/// The heights recorded at the points, checked against the style: present
/// exactly when it has heights, each in the granted range (for a carve,
/// the bed). `None` for a style without
/// heights.
fn point_heights(
    road: &StyledRoad,
    resolved: &Resolved<'_>,
) -> Result<Option<Vec<i32>>, SessionError> {
    let Some(grant) = resolved.grant else {
        if road.heights.is_some() {
            return Err(refuse(
                RefusalCode::InputInvalid,
                "this road style changes no heights, so the road's heights are null",
            ));
        }
        return Ok(None);
    };
    let Some(heights) = &road.heights else {
        return Err(refuse(
            RefusalCode::InputInvalid,
            "this road style changes heights, so the road records one height per point",
        ));
    };
    let (low, high) = (grant.min, grant.max);
    for (number, (&height, point)) in heights.iter().zip(&road.points).enumerate() {
        let [x, y] = *point;
        if !grant.contains(height) {
            return Err(refuse(
                RefusalCode::GrantMissing,
                &format!(
                    "road height {height} at point {} ({x}, {y}) is outside the granted height range {low} to {high}",
                    number + 1
                ),
            ));
        }
    }
    Ok(Some(heights.clone()))
}

/// The grade of every centre cell that gets one (frozen; see the module
/// documentation), in increasing `[x, y]` order: from each segment's own
/// corridor, a cell its slab holds takes [`Axis::height`], the last such
/// segment winning; a cell no slab holds takes the height of the inner
/// point it lies beyond, the last such segment winning; cells before the
/// first point and past the last are left out.
///
/// # Errors
/// [`RefusalCode::InputInvalid`] unless there is one height per point;
/// otherwise as [`corridor::corridor`].
pub fn grade(
    points: &[[i64; 2]],
    heights: &[i32],
    radius: u16,
    bounds: [i64; 4],
) -> Result<BTreeMap<[i64; 2], i32>, SessionError> {
    if heights.len() != points.len() {
        return Err(refuse(
            RefusalCode::InputInvalid,
            "a road records one height per point",
        ));
    }
    let last = points.len().saturating_sub(2);
    let mut spanned = BTreeMap::new();
    let mut cornered = BTreeMap::new();
    for (segment, pair) in points.windows(2).enumerate() {
        let axis = Axis::new(pair[0], pair[1])?;
        let (from, to) = (heights[segment], heights[segment + 1]);
        for at in corridor::corridor(pair, radius, bounds)? {
            if axis.spans(at) {
                spanned.insert(at, axis.height(at, from, to));
            } else if axis.before(at) {
                if segment > 0 {
                    cornered.insert(at, from);
                }
            } else if segment < last {
                cornered.insert(at, to);
            }
        }
    }
    cornered.extend(spanned);
    Ok(cornered)
}

/// The profile's movement limits, which `check_walkable` checks against.
///
/// # Errors
/// [`RefusalCode::TargetUnsupported`] when the profile has none.
fn movement(world: &World) -> Result<Movement, SessionError> {
    world.profile().movement.ok_or_else(|| {
        refuse(
            RefusalCode::TargetUnsupported,
            "the walkable check refused: the World profile has no movement limits (profile movement.max_step), so there is no step to check; draw the road without check_walkable",
        )
    })
}

/// A side edge between two graded cells, each with its height after the
/// road.
type Edge = (([i64; 2], i32), ([i64; 2], i32));

/// The slope check of `check_walkable`: every side edge between two
/// graded cells of existing chunks rises at most `movement.max_step` after
/// the road. Edges to tiles outside the graded cells (the bank, the end
/// caps, the ground beside the road) are side walls and are not checked.
///
/// # Errors
/// [`RefusalCode::TargetUnsupported`] naming the steepest edge (the first
/// in `[x, y]` order among equals) and its rise.
pub fn check_slope(
    heights: &BTreeMap<[i64; 2], (i32, i32)>,
    movement: Movement,
) -> Result<(), SessionError> {
    // The steepest edge so far: its rise, and each end with its height.
    let mut steepest: Option<(u32, Edge)> = None;
    for (&at, &(_, height)) in heights {
        for next in [
            at[0].checked_add(1).map(|x| [x, at[1]]),
            at[1].checked_add(1).map(|y| [at[0], y]),
        ]
        .into_iter()
        .flatten()
        {
            let Some(&(_, other)) = heights.get(&next) else {
                continue;
            };
            let rise = height.abs_diff(other);
            if steepest.is_none_or(|(most, _)| rise > most) {
                steepest = Some((rise, ((at, height), (next, other))));
            }
        }
    }
    let step = movement.max_step;
    let Some((rise, ((at, height), (next, other)))) = steepest.filter(|(rise, _)| *rise > step)
    else {
        return Ok(());
    };
    Err(refuse(
        RefusalCode::TargetUnsupported,
        &format!(
            "road too steep to walk: the side edge from ({}, {}) at height {height} to ({}, {}) at height {other} rises {rise}, more than the profile's movement.max_step {step}; place the points further apart, or record heights closer together",
            at[0], at[1], next[0], next[1]
        ),
    ))
}

/// The ground cells and heights of `plan` as the transaction's operations
/// on `plane` and `layer`: the ground `terrain.set`, then the `height`
/// one, each only when it changes a cell.
#[must_use]
pub fn operations(plane: &str, layer: i32, plan: &RoadPlan<'_>) -> Vec<serde_json::Value> {
    use serde_json::json;
    let mut operations = Vec::new();
    if !plan.ground.is_empty() {
        let cells: Vec<serde_json::Value> = plan
            .ground
            .iter()
            .map(|(at, before, value)| json!({"at": at, "value": value, "expect": before}))
            .collect();
        operations.push(
            json!({"op":"terrain.set","plane":plane,"layer":layer,"grid":plan.grid,"cells":cells}),
        );
    }
    if !plan.heights.is_empty() {
        let cells: Vec<serde_json::Value> = plan
            .heights
            .iter()
            .map(|(at, before, after)| json!({"at": at, "value": after, "expect": before}))
            .collect();
        operations.push(
            json!({"op":"terrain.set","plane":plane,"layer":layer,"grid":"height","cells":cells}),
        );
    }
    operations
}
