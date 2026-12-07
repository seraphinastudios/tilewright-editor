// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Cliff: the heights an
//! [`Action::CliffHeights`](crate::Action::CliffHeights) writes, two flat
//! shelves at a recorded `top` and `bottom` on either side of a straight
//! line between two recorded points (`decisions/0017-cliff.md`;
//! `docs/ENGINE.md`, "Cliff").
//!
//! The rule is part of what a recorded `cliff_heights` step means, so it is
//! frozen here for that kind. With the catalog's `editing.heights` range:
//!
//! - the radius is at least 1, so both shelves are drawn;
//! - the cells are those of a ramp with the same points and radius: the
//!   corridor of the two points with the recorded radius, clipped to the
//!   active view ([`corridor::corridor`]), that lie between the two ends
//!   ([`Axis::spans`]); cells of chunks that do not exist are left out;
//! - the side of a cell `c` is the sign of [`Axis::cross`], `cross(to −
//!   from, c − from)`, in plane coordinates (x to the right, y downward):
//!   negative is on the left seen from `from` looking toward `to`, positive
//!   on the right. Cells on the `drop` side become `bottom`; every other
//!   cell, including those exactly on the line, becomes `top`;
//! - cells already at their height are left out.
//!
//! So every side edge between two covered cells on different sides drops
//! by exactly `top − bottom`, and every other edge between two covered
//! cells is level. Both heights lie in the range, so nothing is clamped. A
//! cliff has no `walkable` and no `check_walkable`: its drop is its
//! meaning. With the profile's `movement`, a drop of at most `max_step` is
//! refused as a step.
use tilewright_editor_preview::PreviewCatalog;
use tilewright_source::World;

use crate::corridor::{self, Axis};
use crate::sculpt::{HeightChange, granted, located, stacks};
use crate::session::refusal::refuse;
use crate::{RefusalCode, SessionError};

/// The largest `top` or `bottom` a cliff names, either way. Part of the
/// `cliff_heights` wire form; it equals the catalog's
/// [`tilewright_editor_preview::MAXIMUM_HEIGHT`], as a ramp's end height
/// bound does.
pub const MAXIMUM_CLIFF_HEIGHT: i32 = crate::sculpt::MAXIMUM_TARGET;

/// Which side of a cliff's line drops to its `bottom`, seen from `from`
/// looking toward `to` on the plane drawn with x to the right and y
/// downward (frozen; see the module documentation).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Side {
    /// The cells with `cross(to − from, c − from) < 0`. A cliff drawn
    /// toward growing x drops toward smaller y.
    Left,
    /// The cells with `cross(to − from, c − from) > 0`. A cliff drawn
    /// toward growing x drops toward growing y.
    Right,
}

impl Side {
    /// The name in the Action JSON form: `"left"` or `"right"`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    /// The side named `name` in the Action JSON form, or `None`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            _ => None,
        }
    }
}

/// A cliff as recorded: its two points, the corridor radius around the
/// line between them (from 1 to [`corridor::MAXIMUM_RADIUS`]: with 0 there
/// are no shelves, only the line's own cells, which along an axis or at
/// 45° are all `top` and on other lines form a one-cell staircase that
/// drops across the line only at scattered side edges), the side that drops,
/// and the heights of its two shelves.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cliff {
    pub from: [i64; 2],
    pub to: [i64; 2],
    pub radius: u16,
    pub drop: Side,
    pub top: i32,
    pub bottom: i32,
}

impl Cliff {
    /// The drop, `top − bottom`, which [`check`] makes positive.
    #[must_use]
    pub const fn drop_height(&self) -> u32 {
        self.top.abs_diff(self.bottom)
    }
}

/// Whether `cell` lies on the low side of the cliff whose axis is `axis`
/// and whose low side is `drop` (frozen): the strict sign of
/// [`Axis::cross`]. A cell on the line is never low.
#[must_use]
pub fn low(axis: Axis, drop: Side, cell: [i64; 2]) -> bool {
    let cross = axis.cross(cell);
    match drop {
        Side::Left => cross < 0,
        Side::Right => cross > 0,
    }
}

/// A cliff height's sanity rule: at most [`MAXIMUM_CLIFF_HEIGHT`] either
/// way.
///
/// # Errors
/// [`RefusalCode::InputBudget`] past the bound.
pub fn check_height(height: i32) -> Result<(), SessionError> {
    if height.unsigned_abs() > MAXIMUM_CLIFF_HEIGHT.unsigned_abs() {
        return Err(refuse(
            RefusalCode::InputBudget,
            "a cliff top or bottom is a height from -1024 to 1024",
        ));
    }
    Ok(())
}

/// The cliff's own input rules, which need no World: two different points
/// at most [`corridor::MAXIMUM_SEGMENT`] steps apart, a radius from 1 to
/// [`corridor::MAXIMUM_RADIUS`], two heights within
/// [`MAXIMUM_CLIFF_HEIGHT`], and `top` above `bottom`. Its axis on success.
///
/// # Errors
/// In this order: [`RefusalCode::InputInvalid`] for one point twice;
/// [`RefusalCode::InputBudget`] for a line or radius past its bound;
/// [`RefusalCode::InputInvalid`] for radius 0;
/// [`RefusalCode::InputBudget`] for a height past its bound;
/// [`RefusalCode::InputInvalid`] when `top` is not above `bottom`.
pub fn check(cliff: &Cliff) -> Result<Axis, SessionError> {
    let axis = Axis::new(cliff.from, cliff.to).map_err(|error| {
        if error.code() == RefusalCode::InputInvalid {
            refuse(
                RefusalCode::InputInvalid,
                "a cliff needs two different points",
            )
        } else {
            error
        }
    })?;
    corridor::check_radius(cliff.radius)?;
    if cliff.radius == 0 {
        // Radius 0 draws no shelves, only the line's own cells: along an
        // axis or at 45° every one lies on the line (top), and on other
        // lines they form a one-cell staircase that drops across the line
        // only at scattered side edges.
        return Err(refuse(
            RefusalCode::InputInvalid,
            "a cliff needs a radius of at least 1 so both shelves are drawn",
        ));
    }
    check_height(cliff.top)?;
    check_height(cliff.bottom)?;
    if cliff.top <= cliff.bottom {
        return Err(refuse(
            RefusalCode::InputInvalid,
            &format!(
                "a cliff's top must be above its bottom: top {} is not above bottom {}",
                cliff.top, cliff.bottom
            ),
        ));
    }
    Ok(axis)
}

/// The height `cell` gets from the cliff whose axis is `axis` (frozen):
/// `bottom` on the low side, `top` elsewhere, on the line included.
#[must_use]
pub fn height(cliff: &Cliff, axis: Axis, cell: [i64; 2]) -> i32 {
    if low(axis, cliff.drop, cell) {
        cliff.bottom
    } else {
        cliff.top
    }
}

/// The cells of `cliff` that its `terrain.set` on the `height` grid changes
/// in `world` under `catalog`, each with its height before and after, in
/// increasing `[x, y]` order: what dispatching an
/// [`Action::CliffHeights`](crate::Action::CliffHeights) prepares, and what
/// a preview of it shows.
///
/// # Errors
/// In this order: the cliff's own rules ([`check`]);
/// [`RefusalCode::GrantMissing`] without `editing.heights`, or with a range
/// that does not hold both `top` and `bottom`;
/// [`RefusalCode::TargetUnsupported`] when the profile has `movement` and
/// the drop is at most its `max_step` (a step, not a cliff);
/// [`RefusalCode::ScopeOutsideView`] for a point outside the active view;
/// [`RefusalCode::InputBudget`] for a corridor of more than
/// [`corridor::MAXIMUM_CORRIDOR_CELLS`] cells in the view;
/// [`RefusalCode::TargetUnsupported`] when a new height would stack past
/// the 32-bit range on this layer; [`RefusalCode::ChangeNone`] when no cell
/// would change, saying how many were already at their height and how many
/// in chunks that do not exist.
pub fn plan(
    world: &World,
    catalog: &PreviewCatalog,
    plane: &str,
    layer: i32,
    cliff: &Cliff,
) -> Result<Vec<HeightChange>, SessionError> {
    let axis = check(cliff)?;
    let grant = granted(catalog)?;
    for (name, height) in [("top", cliff.top), ("bottom", cliff.bottom)] {
        if !grant.contains(height) {
            let (low, high) = (grant.min, grant.max);
            return Err(refuse(
                RefusalCode::GrantMissing,
                &format!(
                    "cliff {name} {height} is outside the granted height range {low} to {high}"
                ),
            ));
        }
    }
    if let Some(movement) = world.profile().movement
        && cliff.drop_height() <= movement.max_step
    {
        return Err(refuse(
            RefusalCode::TargetUnsupported,
            &format!(
                "a cliff drop of {} (top {}, bottom {}) is at most the profile's movement.max_step {}, so it can be walked: that is a step; use Flatten",
                cliff.drop_height(),
                cliff.top,
                cliff.bottom,
                movement.max_step
            ),
        ));
    }
    let (found, base) = located(world, catalog, plane, layer, &[cliff.from, cliff.to])?;
    let cells = corridor::corridor(&[cliff.from, cliff.to], cliff.radius, catalog.view().2)?;
    let mut changes = Vec::new();
    let (mut there, mut missing) = (0usize, 0usize);
    for at in cells.into_iter().filter(|&at| axis.spans(at)) {
        let Some(before) = crate::heights::cell_height(found, layer, at[0], at[1]) else {
            missing += 1;
            continue;
        };
        let after = height(cliff, axis, at);
        stacks(base, after, at, layer)?;
        if before == after {
            there += 1;
        } else {
            changes.push((at, before, after));
        }
    }
    if changes.is_empty() {
        return Err(refuse(
            RefusalCode::ChangeNone,
            &format!(
                "cliff changes no cell: {there} covered cells already at their cliff height, {missing} in map chunks that do not exist (painting terrain there creates them)"
            ),
        ));
    }
    Ok(changes)
}
