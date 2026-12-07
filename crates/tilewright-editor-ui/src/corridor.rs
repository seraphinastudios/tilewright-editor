// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The engine's corridor and axis: the cells an edit recorded by its
//! points covers, and where a cell lies along the line between two of
//! them. A ramp (`ramp_heights`, [`crate::ramp`]) uses both, and a road
//! recorded by its points will use them too. Both are part of what such a
//! recorded step means, so they are frozen here
//! (`decisions/0015-ramp.md`, `docs/ENGINE.md`, "Ramp"):
//!
//! - **The line** between two points is [`line`]: the cells of the
//!   Bresenham line from the first to the second, both included, stepping
//!   one cell along the longer axis each time and along the shorter one
//!   when the doubled error says so (ties step both, as the desktop's own
//!   stroke line does). A line of more than [`MAXIMUM_SEGMENT`] steps is
//!   refused with `input.budget`, never shortened.
//! - **The corridor** of points and a radius `r` is [`corridor`]: the
//!   square of `(2r + 1) × (2r + 1)` cells centred on every cell of the
//!   line between each pair of consecutive points (one point: its square),
//!   clipped to the given bounds, as a set in increasing `[x, y]` order.
//!   A corridor of more than [`MAXIMUM_CORRIDOR_CELLS`] cells is refused
//!   with `input.budget`; unlike the desktop's brush stroke, which stops
//!   adding cells at its cap, a corridor never leaves any out. A road
//!   (`draw_road`, [`crate::draw_road`]) records its points and uses
//!   [`band`]: the corridor of its radius and, beside it, a bank ring.
//! - **The axis** from `from` to `to` is [`Axis`]: a cell `c` lies at
//!   `s = clamp(dot(c − from, to − from), 0, L²)`, `L² = |to − from|²`,
//!   computed in 128-bit integers, so a cell before `from` lies at 0 and
//!   one past `to` at `L²`, and every cell of a cross-section square to
//!   the axis lies at the same `s`. [`Axis::spans`] says whether a cell
//!   lies between the two ends (`0 ≤ dot ≤ L²` before the clamp), and
//!   [`Axis::height`] interpolates between two end heights with the
//!   rounding rule frozen there. [`Axis::cross`] says which side of the
//!   axis a cell lies on, which a cliff (`cliff_heights`,
//!   [`crate::cliff`]) uses.
use std::collections::BTreeSet;

use crate::session::refusal::refuse;
use crate::{RefusalCode, SessionError};

/// The largest corridor radius: the brush's own
/// ([`crate::brush::MAXIMUM_RADIUS`]), a 17-cell-wide corridor.
pub const MAXIMUM_RADIUS: u16 = crate::brush::MAXIMUM_RADIUS;

/// Most cells one corridor covers: the stroke cap
/// ([`crate::brush::MAXIMUM_STROKE_CELLS`]), the most cells one
/// `terrain.set` from a stroke changes.
pub const MAXIMUM_CORRIDOR_CELLS: usize = crate::brush::MAXIMUM_STROKE_CELLS;

/// Most steps of one line between two points: the desktop stroke's own
/// bound ([`crate::brush::MAXIMUM_SEGMENT`]). A view holds at most the
/// stroke cap's cells, so two points of one view are never further apart.
pub const MAXIMUM_SEGMENT: u64 = crate::brush::MAXIMUM_SEGMENT;

/// The number of steps of the line from `from` to `to`: the larger of
/// the two coordinate distances, exact for any `i64` points.
#[must_use]
pub fn steps(from: [i64; 2], to: [i64; 2]) -> u128 {
    let distance = |a: i64, b: i64| (i128::from(b) - i128::from(a)).unsigned_abs();
    distance(from[0], to[0]).max(distance(from[1], to[1]))
}

/// Refuses a line longer than [`MAXIMUM_SEGMENT`] steps.
///
/// # Errors
/// [`RefusalCode::InputBudget`].
fn check_steps(from: [i64; 2], to: [i64; 2]) -> Result<(), SessionError> {
    if steps(from, to) > u128::from(MAXIMUM_SEGMENT) {
        return Err(refuse(
            RefusalCode::InputBudget,
            &format!(
                "the line from ({}, {}) to ({}, {}) is longer than {MAXIMUM_SEGMENT} cells",
                from[0], from[1], to[0], to[1]
            ),
        ));
    }
    Ok(())
}

/// The cells of the line from `from` to `to`, both included, in order
/// (frozen; see the module documentation). `from` alone when both are the
/// same cell.
///
/// # Errors
/// [`RefusalCode::InputBudget`] for a line of more than
/// [`MAXIMUM_SEGMENT`] steps.
pub fn line(from: [i64; 2], to: [i64; 2]) -> Result<Vec<[i64; 2]>, SessionError> {
    check_steps(from, to)?;
    let [x0, y0] = from.map(i128::from);
    let [x1, y1] = to.map(i128::from);
    let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
    let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
    let (mut x, mut y, mut error) = (x0, y0, dx + dy);
    let mut cells = Vec::new();
    loop {
        // Every cell lies between the two ends, so it fits in an i64.
        if let (Ok(cx), Ok(cy)) = (i64::try_from(x), i64::try_from(y)) {
            cells.push([cx, cy]);
        }
        if x == x1 && y == y1 {
            return Ok(cells);
        }
        let doubled = 2 * error;
        if doubled >= dy {
            error += dy;
            x += sx;
        }
        if doubled <= dx {
            error += dx;
            y += sy;
        }
    }
}

/// Whether `[x, y]` lies in `bounds` (`[min_x, min_y, width, height]`).
fn in_bounds([min_x, min_y, width, height]: [i64; 4], [x, y]: [i64; 2]) -> bool {
    let inside = |value: i64, min: i64, size: i64| {
        (i128::from(value) - i128::from(min)) >= 0
            && (i128::from(value) - i128::from(min)) < i128::from(size)
    };
    inside(x, min_x, width) && inside(y, min_y, height)
}

/// The corridor of `points` with `radius`, clipped to `bounds`
/// (`[min_x, min_y, width, height]`), in increasing `[x, y]` order
/// (frozen; see the module documentation). Cells beyond the `i64` range
/// are left out like cells outside the bounds.
///
/// # Errors
/// [`RefusalCode::InputInvalid`] without points;
/// [`RefusalCode::InputBudget`] for a radius past [`MAXIMUM_RADIUS`], a
/// line between consecutive points longer than [`MAXIMUM_SEGMENT`] steps,
/// or more than [`MAXIMUM_CORRIDOR_CELLS`] cells inside the bounds: the
/// whole corridor is refused, never cut short.
pub fn corridor(
    points: &[[i64; 2]],
    radius: u16,
    bounds: [i64; 4],
) -> Result<Vec<[i64; 2]>, SessionError> {
    if points.is_empty() {
        return Err(refuse(
            RefusalCode::InputInvalid,
            "a corridor needs at least one point",
        ));
    }
    check_radius(radius)?;
    squares(points, radius, bounds)
}

/// The widest bank band beside a corridor, in cells: a `draw_road`
/// style's bank (`tilewright_editor_preview::MAXIMUM_ROAD_BANK_WIDTH`).
pub const MAXIMUM_BANK_WIDTH: u16 = tilewright_editor_preview::MAXIMUM_ROAD_BANK_WIDTH;

/// A band's centre and bank, each in increasing `[x, y]` order.
pub type Band = (Vec<[i64; 2]>, Vec<[i64; 2]>);

/// The corridor of `points` with `radius` together with its bank ring of
/// `width` cells (`decisions/0019-draw-road.md`): the corridor of radius
/// plus width (squares reaching up to 12 cells from the line), clipped to
/// `bounds`, split into the corridor of `radius` (the centre) and the
/// rest (the bank), each in increasing `[x, y]` order. With `width` 0 the
/// bank is empty. The cap, [`MAXIMUM_CORRIDOR_CELLS`], counts the centre
/// and the bank together, and the whole band is refused past it.
///
/// # Errors
/// As [`corridor`] for the band's outer edge; [`RefusalCode::InputBudget`]
/// for a radius past [`MAXIMUM_RADIUS`] or a width past
/// [`MAXIMUM_BANK_WIDTH`].
pub fn band(
    points: &[[i64; 2]],
    radius: u16,
    width: u16,
    bounds: [i64; 4],
) -> Result<Band, SessionError> {
    check_radius(radius)?;
    if width > MAXIMUM_BANK_WIDTH {
        return Err(refuse(
            RefusalCode::InputBudget,
            &format!("a bank is at most {MAXIMUM_BANK_WIDTH} cells wide"),
        ));
    }
    let outer = squares(points, radius + width, bounds)?;
    let centre = squares(points, radius, bounds)?;
    let inner: BTreeSet<[i64; 2]> = centre.iter().copied().collect();
    let bank = outer.into_iter().filter(|at| !inner.contains(at)).collect();
    Ok((centre, bank))
}

/// The squares of `radius` along the lines between consecutive `points`,
/// clipped to `bounds`, capped: [`corridor`] without its radius bound.
fn squares(
    points: &[[i64; 2]],
    radius: u16,
    bounds: [i64; 4],
) -> Result<Vec<[i64; 2]>, SessionError> {
    let Some(&first) = points.first() else {
        return Err(refuse(
            RefusalCode::InputInvalid,
            "a corridor needs at least one point",
        ));
    };
    for pair in points.windows(2) {
        check_steps(pair[0], pair[1])?;
    }
    let reach = i64::from(radius);
    let mut cells = BTreeSet::new();
    let mut centres = vec![first];
    for pair in points.windows(2) {
        // The first cell of each line is the previous line's last.
        centres.extend(line(pair[0], pair[1])?.into_iter().skip(1));
    }
    for [x, y] in centres {
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let (Some(cx), Some(cy)) = (x.checked_add(dx), y.checked_add(dy)) else {
                    continue;
                };
                if in_bounds(bounds, [cx, cy])
                    && cells.insert([cx, cy])
                    && cells.len() > MAXIMUM_CORRIDOR_CELLS
                {
                    return Err(refuse(
                        RefusalCode::InputBudget,
                        &format!(
                            "the corridor covers more than {MAXIMUM_CORRIDOR_CELLS} cells; it is refused whole, never cut short: use a smaller radius or a shorter line"
                        ),
                    ));
                }
            }
        }
    }
    Ok(cells.into_iter().collect())
}

/// Whether `cells` are 4-connected: every cell reaches every other through
/// side neighbours in `cells`. An empty set and a single cell are. The
/// cells of a line that is not along an axis with radius 0 are not: the
/// line steps diagonally at least once, and those two cells meet only at a
/// corner (other hops may share a side). A corridor of radius 1 or more
/// always is.
#[must_use]
pub fn connected(cells: &[[i64; 2]]) -> bool {
    let all: BTreeSet<[i64; 2]> = cells.iter().copied().collect();
    let Some(&start) = all.iter().next() else {
        return true;
    };
    let mut reached = BTreeSet::from([start]);
    let mut frontier = vec![start];
    while let Some([x, y]) = frontier.pop() {
        let sides = [
            x.checked_sub(1).map(|x| [x, y]),
            x.checked_add(1).map(|x| [x, y]),
            y.checked_sub(1).map(|y| [x, y]),
            y.checked_add(1).map(|y| [x, y]),
        ];
        for side in sides.into_iter().flatten() {
            if all.contains(&side) && reached.insert(side) {
                frontier.push(side);
            }
        }
    }
    reached.len() == all.len()
}

/// The radius rule: at most [`MAXIMUM_RADIUS`].
///
/// # Errors
/// [`RefusalCode::InputBudget`] past it.
pub fn check_radius(radius: u16) -> Result<(), SessionError> {
    if radius > MAXIMUM_RADIUS {
        return Err(refuse(
            RefusalCode::InputBudget,
            &format!("a corridor radius is at most {MAXIMUM_RADIUS}"),
        ));
    }
    Ok(())
}

/// The axis from `from` to `to`, two different points at most
/// [`MAXIMUM_SEGMENT`] steps apart (frozen; see the module documentation).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Axis {
    from: [i64; 2],
    delta: [i128; 2],
    length_squared: i128,
}

impl Axis {
    /// The axis from `from` to `to`.
    ///
    /// # Errors
    /// [`RefusalCode::InputInvalid`] when they are the same cell (an axis
    /// needs a direction); [`RefusalCode::InputBudget`] when they are more
    /// than [`MAXIMUM_SEGMENT`] steps apart.
    pub fn new(from: [i64; 2], to: [i64; 2]) -> Result<Self, SessionError> {
        if from == to {
            return Err(refuse(
                RefusalCode::InputInvalid,
                "an axis needs two different points",
            ));
        }
        check_steps(from, to)?;
        let delta = [
            i128::from(to[0]) - i128::from(from[0]),
            i128::from(to[1]) - i128::from(from[1]),
        ];
        Ok(Self {
            from,
            delta,
            length_squared: delta[0] * delta[0] + delta[1] * delta[1],
        })
    }

    /// `L²`, the squared length of the axis: what [`Self::position`] gives
    /// at `to` and past it.
    #[must_use]
    pub const fn length_squared(self) -> i128 {
        self.length_squared
    }

    /// Where `cell` lies along the axis: `clamp(dot(cell − from, to −
    /// from), 0, L²)`. Exact for any `i64` cell: each product is below
    /// 2^65 · 2^13.
    #[must_use]
    pub fn position(self, cell: [i64; 2]) -> i128 {
        let offset = [
            i128::from(cell[0]) - i128::from(self.from[0]),
            i128::from(cell[1]) - i128::from(self.from[1]),
        ];
        (offset[0] * self.delta[0] + offset[1] * self.delta[1]).clamp(0, self.length_squared)
    }

    /// Whether `cell` lies between the axis's two ends: `0 ≤ dot(cell −
    /// from, to − from) ≤ L²`, the slab between the lines square to the
    /// axis through `from` and through `to`, both included.
    #[must_use]
    pub fn spans(self, cell: [i64; 2]) -> bool {
        let dot = (i128::from(cell[0]) - i128::from(self.from[0])) * self.delta[0]
            + (i128::from(cell[1]) - i128::from(self.from[1])) * self.delta[1];
        (0..=self.length_squared).contains(&dot)
    }

    /// Whether `cell` lies before the axis's start: `dot(cell − from, to −
    /// from) < 0`, behind the line square to the axis through `from`.
    #[must_use]
    pub fn before(self, cell: [i64; 2]) -> bool {
        let dot = (i128::from(cell[0]) - i128::from(self.from[0])) * self.delta[0]
            + (i128::from(cell[1]) - i128::from(self.from[1])) * self.delta[1];
        dot < 0
    }

    /// Which side of the axis `cell` lies on: `cross(to − from, cell −
    /// from) = dx·(y − from_y) − dy·(x − from_x)`, exact in 128-bit
    /// integers for any `i64` cell. In plane coordinates, x growing to the
    /// right and y growing downward, a negative value is on the left seen
    /// from `from` looking toward `to`, a positive one on the right, and 0
    /// on the line through both ends (frozen for `cliff_heights`; see
    /// [`crate::cliff`]). With y growing upward the signs would swap.
    #[must_use]
    pub fn cross(self, cell: [i64; 2]) -> i128 {
        let offset = [
            i128::from(cell[0]) - i128::from(self.from[0]),
            i128::from(cell[1]) - i128::from(self.from[1]),
        ];
        self.delta[0] * offset[1] - self.delta[1] * offset[0]
    }

    /// The height at `cell` of the even slope from `from_height` at `from`
    /// to `to_height` at `to` (frozen for `ramp_heights`): with `s`
    /// [`Self::position`] and `Δh = to_height − from_height`,
    /// `from_height + ⌊(2·Δh·s + L²) / (2·L²)⌋`, the exact height
    /// `from_height + Δh·s / L²` rounded to the nearest integer, an exact
    /// half upward (toward +∞). Rounding upward commutes with adding a
    /// whole number, so the slope drawn from the other end gives every cell
    /// the same height. Which cells a corridor covers is not symmetric: the
    /// line, and so the corridor, follows the recorded direction, and a
    /// tile can be covered one way and not the other. The result lies
    /// between the two end heights, so it is an `i32`.
    #[must_use]
    pub fn height(self, cell: [i64; 2], from_height: i32, to_height: i32) -> i32 {
        let rise = i128::from(to_height) - i128::from(from_height);
        let doubled = 2 * self.length_squared;
        let step = (2 * rise * self.position(cell) + self.length_squared).div_euclid(doubled);
        let height = i128::from(from_height) + step;
        // Between two i32 values, so this never fails.
        i32::try_from(height).unwrap_or(if rise < 0 { to_height } else { from_height })
    }
}

#[cfg(test)]
mod tests {
    use super::{Axis, MAXIMUM_CORRIDOR_CELLS, corridor, line};
    use crate::RefusalCode;

    #[test]
    fn a_line_includes_both_ends_and_steps_one_cell_at_a_time() {
        assert_eq!(line([0, 0], [0, 0]).unwrap(), [[0, 0]]);
        assert_eq!(
            line([0, 0], [3, 1]).unwrap(),
            [[0, 0], [1, 0], [2, 1], [3, 1]]
        );
        assert_eq!(line([2, 2], [0, 0]).unwrap(), [[2, 2], [1, 1], [0, 0]]);
        assert_eq!(
            line([0, 0], [4097, 0]).unwrap_err().code(),
            RefusalCode::InputBudget
        );
        assert_eq!(line([0, 0], [4096, -4096]).unwrap().len(), 4097);
        assert_eq!(
            line([i64::MAX, 0], [i64::MAX - 1, 0]).unwrap(),
            [[i64::MAX, 0], [i64::MAX - 1, 0]]
        );
    }

    #[test]
    fn a_corridor_is_refused_whole_past_its_cap() {
        let open = [i64::MIN / 2, i64::MIN / 2, i64::MAX, i64::MAX];
        // A line of 4,096 steps with radius 0 is 4,097 cells: one too many.
        let error = corridor(&[[0, 0], [4096, 0]], 0, open).unwrap_err();
        assert_eq!(error.code(), RefusalCode::InputBudget);
        assert_eq!(
            corridor(&[[0, 0], [4095, 0]], 0, open).unwrap().len(),
            MAXIMUM_CORRIDOR_CELLS
        );
        // Clipped to bounds, the same line fits.
        assert_eq!(
            corridor(&[[0, 0], [4096, 0]], 0, [0, 0, 10, 1])
                .unwrap()
                .len(),
            10
        );
        assert_eq!(
            corridor(&[[0, 0]], 9, open).unwrap_err().code(),
            RefusalCode::InputBudget
        );
        assert_eq!(
            corridor(&[], 0, open).unwrap_err().code(),
            RefusalCode::InputInvalid
        );
    }

    #[test]
    fn connected_means_joined_through_side_neighbours() {
        assert!(super::connected(&[]));
        assert!(super::connected(&[[5, 5]]));
        assert!(super::connected(&[[0, 0], [1, 0], [1, 1]]));
        assert!(!super::connected(&[[0, 0], [1, 1]]));
        assert!(!super::connected(&[[0, 0], [2, 0]]));
        assert!(super::connected(&[[i64::MAX, 0], [i64::MAX - 1, 0]]));
    }

    #[test]
    fn the_axis_clamps_beyond_its_ends_and_rounds_halves_up() {
        let axis = Axis::new([0, 0], [4, 0]).unwrap();
        assert_eq!(axis.length_squared(), 16);
        assert_eq!(axis.position([-3, 7]), 0);
        assert_eq!(axis.position([2, -9]), 8);
        assert_eq!(axis.position([9, 0]), 16);
        // 0 to 2 over 4: 0, 0.5, 1, 1.5, 2 → 0, 1, 1, 2, 2.
        let heights: Vec<i32> = (0..=4).map(|x| axis.height([x, 0], 0, 2)).collect();
        assert_eq!(heights, [0, 1, 1, 2, 2]);
        // Drawn from the other end, the same heights.
        let back = Axis::new([4, 0], [0, 0]).unwrap();
        let again: Vec<i32> = (0..=4).map(|x| back.height([x, 0], 2, 0)).collect();
        assert_eq!(again, heights);
        // Negative halves round up too: 0 to -2 gives 0, -0.5 → 0, -1, -1.5 → -1, -2.
        let down: Vec<i32> = (0..=4).map(|x| axis.height([x, 0], 0, -2)).collect();
        assert_eq!(down, [0, 0, -1, -1, -2]);
        // The integer extremes.
        assert_eq!(axis.height([2, 0], i32::MIN, i32::MAX), 0);
        assert_eq!(axis.height([4, 0], i32::MIN, i32::MAX), i32::MAX);
        assert_eq!(axis.height([0, 0], i32::MAX, i32::MIN), i32::MAX);
        assert_eq!(
            Axis::new([1, 1], [1, 1]).unwrap_err().code(),
            RefusalCode::InputInvalid
        );
    }
}
