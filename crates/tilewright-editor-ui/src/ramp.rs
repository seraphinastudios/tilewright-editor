// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Ramp: the heights an [`Action::RampHeights`](crate::Action::RampHeights)
//! writes, an even slope between two recorded points and the heights
//! recorded at them (`decisions/0015-ramp.md`; `docs/ENGINE.md`, "Ramp").
//!
//! The rule is part of what a recorded `ramp_heights` step means, so it is
//! frozen here for that kind. With the catalog's `editing.heights` range:
//!
//! - the cells are those of the corridor of the two points with the
//!   recorded radius, clipped to the active view
//!   ([`crate::corridor::corridor`]), that lie between the two ends
//!   ([`Axis::spans`]): the corridor's squares reach past each end, and
//!   those cells are left out, so a ramp continued from another one's end
//!   never rewrites the end of the first; cells of chunks that do not
//!   exist are left out too;
//! - each other cell `c` becomes [`Axis::height`]: `from_height +
//!   ⌊(2·Δh·s + L²) / (2·L²)⌋`, `s = dot(c − from, to − from)` its place
//!   along the axis, so every cross-section is level; an exact half
//!   rounds upward;
//! - cells already at their height are left out.
//!
//! Both end heights lie in the range, and every height lies between them,
//! so nothing is clamped. Recorded with `check_walkable`, the result is
//! then checked, not changed: the ramp's cells (before cells of missing
//! chunks are left out) must be 4-connected ([`corridor::connected`]),
//! which a radius of 0 on a line that is not along an axis is not, and
//! every side edge between two of them must be a step under the profile's
//! `movement.max_step`, or the whole ramp is refused ([`check_slope`]). Edges from a ramp cell to a
//! tile outside the ramp, its side walls, are not checked.
use std::collections::BTreeMap;
use tilewright_editor_preview::PreviewCatalog;
use tilewright_source::{Movement, World};

use crate::corridor::{self, Axis};
use crate::sculpt::{HeightChange, granted, located, stacks};
use crate::session::refusal::refuse;
use crate::{RefusalCode, SessionError};

/// The largest end height a ramp names, either way. Part of the
/// `ramp_heights` wire form; it equals the catalog's
/// [`tilewright_editor_preview::MAXIMUM_HEIGHT`], as a flatten's target
/// bound does.
pub const MAXIMUM_RAMP_HEIGHT: i32 = crate::sculpt::MAXIMUM_TARGET;

/// A ramp as recorded: its two points, the corridor radius around the line
/// between them (0 is one cell wide, at most
/// [`corridor::MAXIMUM_RADIUS`]), and the heights at its two ends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ramp {
    pub from: [i64; 2],
    pub to: [i64; 2],
    pub radius: u16,
    pub from_height: i32,
    pub to_height: i32,
}

/// A ramp end height's sanity rule: at most [`MAXIMUM_RAMP_HEIGHT`] either
/// way.
///
/// # Errors
/// [`RefusalCode::InputBudget`] past the bound.
pub fn check_height(height: i32) -> Result<(), SessionError> {
    if height.unsigned_abs() > MAXIMUM_RAMP_HEIGHT.unsigned_abs() {
        return Err(refuse(
            RefusalCode::InputBudget,
            "a ramp end height is a height from -1024 to 1024",
        ));
    }
    Ok(())
}

/// The ramp's own input rules, which need no World: two different points
/// at most [`corridor::MAXIMUM_SEGMENT`] steps apart, a radius at most
/// [`corridor::MAXIMUM_RADIUS`] and two end heights within
/// [`MAXIMUM_RAMP_HEIGHT`]. Its axis on success.
///
/// # Errors
/// [`RefusalCode::InputInvalid`] for one point twice;
/// [`RefusalCode::InputBudget`] past any bound.
pub fn check(ramp: &Ramp) -> Result<Axis, SessionError> {
    let axis = Axis::new(ramp.from, ramp.to).map_err(|error| {
        if error.code() == RefusalCode::InputInvalid {
            refuse(
                RefusalCode::InputInvalid,
                "a ramp needs two different points",
            )
        } else {
            error
        }
    })?;
    corridor::check_radius(ramp.radius)?;
    check_height(ramp.from_height)?;
    check_height(ramp.to_height)?;
    Ok(axis)
}

/// The cells of `ramp` that its `terrain.set` on the `height` grid changes
/// in `world` under `catalog`, each with its height before and after, in
/// increasing `[x, y]` order: what dispatching an
/// [`Action::RampHeights`](crate::Action::RampHeights) prepares, and what a
/// preview of it shows.
///
/// # Errors
/// In this order: the ramp's own rules ([`check`]);
/// [`RefusalCode::GrantMissing`] without `editing.heights`, or with a range
/// that does not hold both end heights; with `check_walkable`,
/// [`RefusalCode::TargetUnsupported`] when the profile has no `movement`;
/// [`RefusalCode::ScopeOutsideView`] for a point outside the active view;
/// [`RefusalCode::InputBudget`] for a corridor of more than
/// [`corridor::MAXIMUM_CORRIDOR_CELLS`] cells in the view;
/// [`RefusalCode::TargetUnsupported`] when, with `check_walkable`, the
/// ramp's cells are not 4-connected; always when a new height would stack
/// past the 32-bit range on this layer; or, with `check_walkable`, when a
/// side edge between two ramp cells rises more than `max_step`
/// ([`check_slope`]); [`RefusalCode::ChangeNone`] when no cell would
/// change, saying how many were already at their height and how many in
/// chunks that do not exist.
pub fn plan(
    world: &World,
    catalog: &PreviewCatalog,
    plane: &str,
    layer: i32,
    ramp: &Ramp,
    check_walkable: bool,
) -> Result<Vec<HeightChange>, SessionError> {
    let axis = check(ramp)?;
    let grant = granted(catalog)?;
    for (name, height) in [("from", ramp.from_height), ("to", ramp.to_height)] {
        if !grant.contains(height) {
            let (low, high) = (grant.min, grant.max);
            return Err(refuse(
                RefusalCode::GrantMissing,
                &format!(
                    "ramp {name}_height {height} is outside the granted height range {low} to {high}"
                ),
            ));
        }
    }
    let movement = check_walkable.then(|| movement(world)).transpose()?;
    let (found, base) = located(world, catalog, plane, layer, &[ramp.from, ramp.to])?;
    let cells = corridor::corridor(&[ramp.from, ramp.to], ramp.radius, catalog.view().2)?;
    let cells: Vec<[i64; 2]> = cells.into_iter().filter(|&at| axis.spans(at)).collect();
    if movement.is_some() && !corridor::connected(&cells) {
        return Err(refuse(
            RefusalCode::TargetUnsupported,
            &format!(
                "the walkable check refused: with radius {} the ramp's tiles are not all joined through side neighbours, so a side step cannot cross every hop and its slope cannot be checked; use a radius of at least 1",
                ramp.radius
            ),
        ));
    }
    let mut heights = BTreeMap::new();
    let mut missing = 0usize;
    for at in cells {
        let Some(before) = crate::heights::cell_height(found, layer, at[0], at[1]) else {
            missing += 1;
            continue;
        };
        let after = axis.height(at, ramp.from_height, ramp.to_height);
        stacks(base, after, at, layer)?;
        heights.insert(at, (before, after));
    }
    if let Some(movement) = movement {
        check_slope(&heights, ramp, movement)?;
    }
    let there = heights
        .values()
        .filter(|(before, after)| before == after)
        .count();
    let changes: Vec<HeightChange> = heights
        .into_iter()
        .filter(|(_, (before, after))| before != after)
        .map(|(at, (before, after))| (at, before, after))
        .collect();
    if changes.is_empty() {
        return Err(refuse(
            RefusalCode::ChangeNone,
            &format!(
                "ramp changes no cell: {there} covered cells already at their ramp height, {missing} in map chunks that do not exist (painting terrain there creates them)"
            ),
        ));
    }
    Ok(changes)
}

/// The profile's movement limits, which `check_walkable` checks against.
///
/// # Errors
/// [`RefusalCode::TargetUnsupported`] when the profile has none.
fn movement(world: &World) -> Result<Movement, SessionError> {
    world.profile().movement.ok_or_else(|| {
        refuse(
            RefusalCode::TargetUnsupported,
            "the walkable check refused: the World profile has no movement limits (profile movement.max_step), so there is no step to check; ramp without check_walkable",
        )
    })
}

/// A side edge between two ramp cells, each with its height after the ramp.
type Edge = (([i64; 2], i32), ([i64; 2], i32));

/// The slope check of `check_walkable`: every side edge between two cells
/// of `heights` (the ramp's cells of existing chunks in the view, each with
/// its height before and after) rises at most `movement.max_step` after
/// the ramp. Edges to tiles outside the ramp are not checked: a ramp cut
/// into a slope has walls, and one raised above flat ground has steep sides.
///
/// # Errors
/// [`RefusalCode::TargetUnsupported`] naming the steepest edge (the first
/// in `[x, y]` order among equals), its rise, and how far apart the ends
/// would have to be to pass.
pub fn check_slope(
    heights: &BTreeMap<[i64; 2], (i32, i32)>,
    ramp: &Ramp,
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
    let total = ramp.from_height.abs_diff(ramp.to_height);
    let apart = corridor::steps(ramp.from, ramp.to);
    let advice = if step == 0 {
        "a max_step of 0 allows no rise at all, so no ramp between two different heights passes"
            .to_owned()
    } else {
        let needed = total.div_ceil(step);
        format!(
            "the ramp rises {total} between ends {apart} tiles apart along x or y; with its ends at least {needed} tiles apart along x or y it would pass"
        )
    };
    Err(refuse(
        RefusalCode::TargetUnsupported,
        &format!(
            "ramp too steep to walk: the side edge from ({}, {}) at height {height} to ({}, {}) at height {other} rises {rise}, more than the profile's movement.max_step {step}; {advice}",
            at[0], at[1], next[0], next[1]
        ),
    ))
}
