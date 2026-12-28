// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Object scatter: where an
//! [`Action::ScatterObjects`](crate::Action::ScatterObjects) places which
//! object (`decisions/0026-scatter-objects.md`; `docs/ENGINE.md`, "Scatter
//! objects").
//!
//! The rule is part of what a recorded `scatter_objects` step means, so it
//! is frozen here for that kind. With `mix`, `G` and a cell's draw `h` as
//! terrain scatter defines them ([`crate::scatter`]):
//!
//! - **Density.** A covered tile is drawn when
//!   `((h >> 32) * 1000) >> 32 < density`.
//! - **Kind.** `k = mix(h + G)` chooses the entry by weight, as a palette
//!   value is chosen, with the entries in the order the action lists them.
//! - **Free ground.** An object covers its prototype's catalog `footprint`
//!   from its tile on. A drawn tile stays free when the object would cover a
//!   tile that another top-level object covers, or one that holds no value on
//!   any ground grid; or, when the action names `ground`, one that does not
//!   hold one of its values on its grid.
//! - **Distance to what stands there.** Between two objects it is the
//!   distance of the nearest two tiles they cover:
//!   `dx² + dy²`, compared with `distance²`. A drawn tile stays free when an
//!   object of one of the entries' prototypes is nearer than `distance`,
//!   whoever placed it, also outside the view.
//! - **Distance to each other.** Of the tiles left, one gets its object when
//!   no other nearer than `distance` has a lower `(mix(k + G), x, y)`. Each
//!   tile is judged against all of them, so neither the order of the tiles
//!   nor of the pointer matters.
//!
//! World picks an object's variant from its mix and tile; nothing about
//! looks is decided here.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use tilewright_editor_preview::{
    MAXIMUM_FOOTPRINT, MAXIMUM_SCATTER_DENSITY, MAXIMUM_SCATTER_DISTANCE, MAXIMUM_SCATTER_ENTRIES,
    MAXIMUM_SCATTER_GROUND, MAXIMUM_SCATTER_WEIGHT, ObjectScatter, PreviewCatalog, ScatterGround,
};
use tilewright_source::World;

use crate::scatter::{draw, next};
use crate::session::{look, refusal::refuse};
use crate::{RefusalCode, SessionError};

/// The most objects one `scatter_objects` places. Above it the action is
/// refused whole with `input.budget`, never cut short: the bound of a road's
/// wall, whose inserts cost World the same (`decisions/0020-road-walls.md`,
/// "The cap").
pub const MAXIMUM_SCATTERED_OBJECTS: usize = 1024;

/// One object a scatter places: its plane tile and its entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scattered {
    pub at: [i64; 2],
    pub entry: usize,
}

/// What a `scatter_objects` does, and what became of the other tiles its
/// density drew.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ScatterPlan {
    /// The new objects, in increasing order of x, then y.
    pub objects: Vec<Scattered>,
    /// Drawn tiles left free because an object is there, or no ground, or
    /// ground the action does not name.
    pub blocked: usize,
    /// Drawn tiles left free to keep the distance.
    pub near: usize,
}

/// The bounds of a scatter's settings.
///
/// # Errors
/// `input.budget` for too many entries or ground values, `input.invalid`
/// for none, a number outside its range, or ground values that are not
/// distinct and in increasing order.
pub fn check(scatter: &ObjectScatter) -> Result<(), SessionError> {
    let invalid = |message: &str| Err(refuse(RefusalCode::InputInvalid, message));
    if scatter.entries.len() > MAXIMUM_SCATTER_ENTRIES {
        return Err(refuse(
            RefusalCode::InputBudget,
            &format!("an object scatter has at most {MAXIMUM_SCATTER_ENTRIES} entries"),
        ));
    }
    if scatter.entries.is_empty() {
        return invalid("an object scatter has at least one entry");
    }
    if !scatter
        .entries
        .iter()
        .all(|entry| (1..=MAXIMUM_SCATTER_WEIGHT).contains(&entry.weight))
    {
        return invalid("an entry's weight is from 1 to 10000");
    }
    if !(1..=MAXIMUM_SCATTER_DENSITY).contains(&scatter.density) {
        return invalid("an object scatter's density is from 1 to 1000");
    }
    if !(1..=MAXIMUM_SCATTER_DISTANCE).contains(&scatter.distance) {
        return invalid("an object scatter's distance is from 1 to 16");
    }
    if let Some(ground) = &scatter.ground {
        if ground.values.len() > MAXIMUM_SCATTER_GROUND {
            return Err(refuse(
                RefusalCode::InputBudget,
                &format!("an object scatter names at most {MAXIMUM_SCATTER_GROUND} ground values"),
            ));
        }
        if ground.values.is_empty() || !ground.values.windows(2).all(|pair| pair[0] < pair[1]) {
            return invalid(
                "an object scatter's ground values are at least one, distinct and ordered",
            );
        }
    }
    Ok(())
}

/// The tiles an object covers: its own, and its size.
type Covered = ([i64; 2], [i64; 2]);

/// Whether two objects are nearer than `distance`, by the nearest two tiles
/// they cover.
fn nearer(a: Covered, b: Covered, distance: i64) -> bool {
    let gap = |axis: usize| {
        let (a, a_size, b, b_size) = (a.0[axis], a.1[axis], b.0[axis], b.1[axis]);
        // The larger of the two differences between facing edges, or 0 when
        // the ranges meet. Saturating: tiles at the ends of the range are
        // far apart anyway.
        b.saturating_sub(a.saturating_add(a_size - 1))
            .max(a.saturating_sub(b.saturating_add(b_size - 1)))
            .clamp(0, distance)
    };
    let (dx, dy) = (gap(0), gap(1));
    dx * dx + dy * dy < distance * distance
}

/// The size of an object of `proto`: its catalog `footprint`, 1 × 1 by
/// default.
fn size_of(catalog: &PreviewCatalog, proto: &str) -> [i64; 2] {
    catalog
        .placement(proto)
        .unwrap_or_default()
        .tiles()
        .map(i64::from)
}

/// The tiles of `covered`.
fn tiles((at, size): Covered) -> impl Iterator<Item = [i64; 2]> {
    (0..size[0])
        .flat_map(move |dx| (0..size[1]).map(move |dy| (dx, dy)))
        .filter_map(move |(dx, dy)| Some([at[0].checked_add(dx)?, at[1].checked_add(dy)?]))
}

/// The top-level objects of `plane` and `layer` that can matter to a scatter
/// over `cells`.
struct Standing {
    /// Every tile one of them covers.
    covered: BTreeSet<[i64; 2]>,
    /// Those of the entries' prototypes, by increasing x.
    own: Vec<Covered>,
}

impl Standing {
    fn of(
        world: &World,
        catalog: &PreviewCatalog,
        (plane, layer): (&str, i32),
        cells: &[[i64; 2]],
        scatter: &ObjectScatter,
    ) -> Self {
        let mut standing = Self {
            covered: BTreeSet::new(),
            own: Vec::new(),
        };
        let Some(plane) = world.planes().get(plane) else {
            return standing;
        };
        let size = i64::from(plane.chunk_size).max(1);
        // No object further away than this covers a tile a new one covers,
        // or is nearer to one than the distance.
        let reach = i64::from(MAXIMUM_FOOTPRINT) + i64::from(scatter.distance);
        let chunks = |at: i64| {
            let first = at.saturating_mul(size);
            first.saturating_sub(reach).div_euclid(size)
                ..=first.saturating_add(size - 1 + reach).div_euclid(size)
        };
        let under: BTreeSet<[i64; 2]> = cells
            .iter()
            .map(|&[x, y]| [x.div_euclid(size), y.div_euclid(size)])
            .collect();
        let near: BTreeSet<[i64; 2]> = under
            .iter()
            .flat_map(|&[cx, cy]| chunks(cx).flat_map(move |x| chunks(cy).map(move |y| [x, y])))
            .collect();
        for [cx, cy] in near {
            let Some(chunk) = plane.chunks.get(&(layer, cx, cy)) else {
                continue;
            };
            for object in &chunk.objects {
                let Some([lx, ly]) = object.at else { continue };
                let at = [cx * size + i64::from(lx), cy * size + i64::from(ly)];
                let covered = (at, size_of(catalog, &object.proto));
                standing.covered.extend(tiles(covered));
                if scatter
                    .entries
                    .iter()
                    .any(|entry| entry.proto == object.proto)
                {
                    standing.own.push(covered);
                }
            }
        }
        standing.own.sort_unstable();
        standing
    }

    /// Whether one of the entries' own kinds stands nearer to `object` than
    /// `distance`.
    fn near(&self, object: Covered, distance: i64) -> bool {
        let from = object.0[0].saturating_sub(i64::from(MAXIMUM_FOOTPRINT) + distance);
        let to = object.0[0]
            .saturating_add(object.1[0])
            .saturating_add(distance);
        let first = self.own.partition_point(|own| own.0[0] < from);
        self.own[first..]
            .iter()
            .take_while(|own| own.0[0] <= to)
            .any(|own| nearer(object, *own, distance))
    }
}

/// Whether every tile of `object` holds ground a scatter may stand on.
fn on_ground(
    world: &World,
    (plane, layer): (&str, i32),
    ground: Option<(&ScatterGround, usize)>,
    object: Covered,
) -> Result<bool, SessionError> {
    let grids = world.profile().ground_layers.len();
    for tile in tiles(object) {
        let value = |index| crate::fill::ground_value(world, plane, layer, index, tile);
        let stands = if let Some((ground, index)) = ground {
            value(index)?.is_some_and(|value| ground.values.iter().any(|allowed| allowed == value))
        } else {
            let mut any = false;
            for index in 0..grids {
                any = any || value(index)?.is_some();
            }
            any
        };
        if !stands {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether the catalog grants every entry's prototype and the World has its
/// look.
fn granted(
    world: &World,
    catalog: &PreviewCatalog,
    scatter: &ObjectScatter,
) -> Result<(), SessionError> {
    for (index, entry) in scatter.entries.iter().enumerate() {
        if !catalog.editing().objects.contains_key(&entry.proto) {
            return Err(SessionError::new(
                RefusalCode::GrantMissing,
                format!(
                    "object scatter refused: the catalog does not grant the prototype of entry {}",
                    index + 1
                ),
            ));
        }
        if let Some(look) = &entry.look {
            look::offered(world, &entry.proto, look)?;
        }
    }
    Ok(())
}

/// A drawn tile on free ground, what its object covers, and its rank: the
/// lower one of two that are too near gets its object.
type Candidate = (Scattered, Covered, u64);

/// Which of `left`, in cell order, no other nearer than `distance` outranks.
fn winners(left: &[Candidate], distance: i64) -> Vec<bool> {
    let widest = left.iter().map(|(_, covers, _)| covers.1[0]).max();
    let widest = widest.unwrap_or(1);
    // Whether `b`, right of `a` or in its column, is too far right to be
    // near an `a` this wide.
    let apart = |a: &Candidate, width: i64, b: &Candidate| {
        b.0.at[0].saturating_sub(a.0.at[0]) >= width - 1 + distance
    };
    left.iter()
        .enumerate()
        .map(|(index, a)| {
            // The cells come by increasing x, so both ways lead away from
            // `a`, and the first that outranks it decides.
            let after = left[index + 1..]
                .iter()
                .take_while(|b| !apart(a, a.1.1[0], b));
            let before = left[..index]
                .iter()
                .rev()
                .take_while(|b| !apart(b, widest, a));
            !after
                .chain(before)
                .any(|b| (b.2, b.0.at) < (a.2, a.0.at) && nearer(a.1, b.1, distance))
        })
        .collect()
}

/// The objects a scatter of `scatter` with `seed` over `cells` places in
/// `world` under `catalog`: what dispatching an
/// [`Action::ScatterObjects`](crate::Action::ScatterObjects) prepares, and
/// what the desktop's live preview draws.
///
/// # Errors
/// In this order: the stroke rule and [`check`] (input codes),
/// [`RefusalCode::GrantMissing`] for an entry's prototype,
/// [`RefusalCode::InputInvalid`] for a look it does not have,
/// [`RefusalCode::TargetUnknown`] for a ground grid the profile does not
/// have, [`RefusalCode::ScopeOutsideView`], [`RefusalCode::InputBudget`] for
/// more than [`MAXIMUM_SCATTERED_OBJECTS`] and [`RefusalCode::ChangeNone`]
/// for none.
pub fn plan(
    world: &World,
    catalog: &PreviewCatalog,
    plane: &str,
    layer: i32,
    cells: &[[i64; 2]],
    scatter: &ObjectScatter,
    seed: u32,
) -> Result<ScatterPlan, SessionError> {
    crate::session::stroke_cells(cells)?;
    check(scatter)?;
    granted(world, catalog, scatter)?;
    let ground = match &scatter.ground {
        None => None,
        Some(ground) => Some((
            ground,
            world
                .profile()
                .ground_layers
                .iter()
                .position(|grid| *grid == ground.grid)
                .ok_or_else(|| refuse(RefusalCode::TargetUnknown, "unknown ground grid"))?,
        )),
    };
    if !cells
        .iter()
        .all(|&[x, y]| catalog.tile_in_active_view(plane, layer, x, y))
    {
        return Err(refuse(
            RefusalCode::ScopeOutsideView,
            "objects can only be scattered on tiles of the active view",
        ));
    }
    let total: u64 = scatter
        .entries
        .iter()
        .map(|entry| u64::from(entry.weight))
        .sum();
    let sizes: Vec<[i64; 2]> = scatter
        .entries
        .iter()
        .map(|entry| size_of(catalog, &entry.proto))
        .collect();
    let distance = i64::from(scatter.distance);
    let standing = Standing::of(world, catalog, (plane, layer), cells, scatter);
    let mut found = ScatterPlan::default();
    let mut left: Vec<Candidate> = Vec::new();
    for &at in cells {
        let h = draw(seed, layer, at);
        if ((h >> 32) * u64::from(MAXIMUM_SCATTER_DENSITY)) >> 32 >= u64::from(scatter.density) {
            continue;
        }
        let k = next(h);
        let r = ((k >> 32) * total) >> 32;
        let mut sum = 0u64;
        let entry = scatter
            .entries
            .iter()
            .position(|entry| {
                sum += u64::from(entry.weight);
                r < sum
            })
            .ok_or_else(|| refuse(RefusalCode::Internal, "no scatter entry"))?;
        let object = (at, sizes[entry]);
        if tiles(object).any(|tile| standing.covered.contains(&tile))
            || !on_ground(world, (plane, layer), ground, object)?
        {
            found.blocked += 1;
        } else if standing.near(object, distance) {
            found.near += 1;
        } else {
            left.push((Scattered { at, entry }, object, next(k)));
        }
    }
    let kept = winners(&left, distance);
    found.near += kept.iter().filter(|kept| !**kept).count();
    found.objects = left
        .iter()
        .zip(&kept)
        .filter(|(_, kept)| **kept)
        .map(|((object, _, _), _)| *object)
        .collect();
    if found.objects.len() > MAXIMUM_SCATTERED_OBJECTS {
        return Err(SessionError::new(
            RefusalCode::InputBudget,
            format!(
                "object scatter refused: it would place {} objects, more than the {MAXIMUM_SCATTERED_OBJECTS} one action places; cover fewer tiles or scatter them thinner",
                found.objects.len()
            ),
        ));
    }
    if found.objects.is_empty() {
        return Err(SessionError::new(
            RefusalCode::ChangeNone,
            format!(
                "object scatter places nothing on these tiles{}",
                free_words(&found)
            ),
        ));
    }
    Ok(found)
}

/// The drawn tiles that stay free, as the end of a sentence: `; 3 blocked, 2
/// too near`, or nothing.
#[must_use]
pub fn free_words(plan: &ScatterPlan) -> String {
    let mut words = String::new();
    for (count, what) in [(plan.blocked, "blocked"), (plan.near, "too near")] {
        if count > 0 {
            let _ = write!(
                words,
                "{}{count} {what}",
                if words.is_empty() { "; " } else { ", " }
            );
        }
    }
    words
}

/// At most this many prototypes are counted by name in the summary.
const MAXIMUM_PROTOS: usize = 8;

/// The plan's objects by prototype, in name order: `12 pine, 3 stone`.
#[must_use]
pub fn count_words(scatter: &ObjectScatter, plan: &ScatterPlan) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for object in &plan.objects {
        if let Some(entry) = scatter.entries.get(object.entry) {
            *counts.entry(entry.proto.as_str()).or_default() += 1;
        }
    }
    let mut words: Vec<String> = counts
        .iter()
        .take(MAXIMUM_PROTOS)
        .map(|(proto, count)| format!("{count} {}", crate::removal::short(proto)))
        .collect();
    if counts.len() > MAXIMUM_PROTOS {
        let rest: usize = counts.values().skip(MAXIMUM_PROTOS).sum();
        words.push(format!("{rest} of other prototypes"));
    }
    words.join(", ")
}

/// The summary note of a scatter, first among its notes.
pub(crate) fn note(scatter: &ObjectScatter, cells: usize, plan: &ScatterPlan) -> String {
    let count = plan.objects.len();
    format!(
        "Scatters {count} object{} over {cells} tile{}: {}{}.",
        if count == 1 { "" } else { "s" },
        if cells == 1 { "" } else { "s" },
        count_words(scatter, plan),
        free_words(plan)
    )
}

#[cfg(test)]
mod tests {
    use super::nearer;

    #[test]
    fn the_distance_is_between_the_nearest_tiles_covered() {
        let one = |x, y| ([x, y], [1, 1]);
        // The same tile is nearer than 1, any other tile is not.
        assert!(nearer(one(3, 3), one(3, 3), 1));
        assert!(!nearer(one(3, 3), one(4, 4), 1));
        // Two apart along an axis is not nearer than 2; a diagonal step is.
        assert!(!nearer(one(0, 0), one(2, 0), 2));
        assert!(nearer(one(0, 0), one(1, 1), 2));
        assert!(nearer(one(0, 0), one(-1, 0), 2));
        // (3, 4) is exactly 5.
        assert!(!nearer(one(0, 0), one(3, -4), 5));
        assert!(nearer(one(0, 0), one(3, -4), 6));
        // A 3 x 2 object covers (0, 0) to (2, 1).
        let wide = ([0, 0], [3, 2]);
        assert!(nearer(wide, one(2, 1), 1));
        assert!(!nearer(wide, one(3, 1), 1));
        assert!(nearer(one(3, 1), wide, 2));
        assert!(!nearer(one(4, 0), wide, 2));
        // The ends of the range do not overflow.
        assert!(!nearer(one(i64::MIN, 0), one(i64::MAX, 0), 16));
    }
}
