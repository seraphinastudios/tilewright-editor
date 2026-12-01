// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Keep walkable: the ramp clamp a height edit recorded with `walkable`
//! applies after its own rule ([`crate::sculpt`]), so that every side edge
//! it touches is a step both ways under the profile's movement limits
//! (World's reference rule, FORMAT.md section 5.1; `docs/ENGINE.md`, "Keep
//! walkable"; `decisions/0012-keep-walkable.md`).
//!
//! With `k` the profile's `max_step`, computed in 64-bit integers:
//!
//! - The tiles considered are those of the active view whose chunk on the
//!   edit's plane and layer exists and holds content
//!   ([`tilewright_source::Chunk::has_content`]), or holds a cell the
//!   edit's own rule changes (such a chunk may hold content afterwards
//!   even when it held none: it is read as present). A chunk that does not
//!   exist, or an empty one the edit does not touch, breaks every path,
//!   as it leaves its edges unjudged.
//! - `U` is the considered tiles the edit leaves at their height. Each
//!   changed cell `c` is clamped into `[max over u of (h(u) - k·d(c, u)),
//!   min over u of (h(u) + k·d(c, u))]`, met with the granted range, where
//!   `d` is the 4-neighbour distance from `c` to `u` along changed cells
//!   (every tile of the path but `u` is changed); a cell no tile of `U`
//!   reaches so is not bounded. Paths through unchanged tiles are not
//!   counted: the edges between them are the ground's own, and a cliff the
//!   edit does not touch would otherwise bound cells far from it.
//! - The interval is also met with the heights from the cell's height
//!   before to the rule's new height: an edit is reduced, never reversed
//!   (a raise never lowers a cell, a lower never raises one, a smooth
//!   moves a cell only toward its smoothed height).
//! - A cell whose interval is empty is held: left at its height and
//!   counted in `U`, and the bounds are worked out again. Cells whose own
//!   unchanged side neighbours already leave no height are held at once,
//!   and then those beside them that this pins in turn. Of the other cells
//!   with an empty interval, those at a steep edge of the committed ground
//!   (a side neighbour more than `k` away) are held first, as holding them
//!   can make room for the cells behind them; only when there are none are
//!   all the cells with an empty interval held. Once no interval is empty,
//!   both cells of every pair of changed side neighbours whose clamped
//!   heights still differ by more than `k` are held, and the bounds worked
//!   out again. Each round holds at least one more cell, so this ends.
//! - Cells the clamp leaves at their old height are left out, as the
//!   tool's own rule leaves out cells it does not change.
//!
//! The result: every side edge between two considered tiles that touches a
//! changed cell is a step both ways. Tiles outside the active view are
//! never read, so an edge from a changed cell on the view's edge to the
//! tile beyond it is not considered, as smooth reads nothing beyond it.
use std::collections::{BTreeMap, BinaryHeap};
use tilewright_editor_preview::{HeightGrant, PreviewCatalog};
use tilewright_source::{Movement, Plane, World};

use crate::Action;
use crate::sculpt::HeightChange;
use crate::session::refusal::refuse;
use crate::{RefusalCode, SessionError};

/// The profile's movement limits, which a `walkable` edit keeps.
///
/// # Errors
/// [`RefusalCode::TargetUnsupported`] when the profile has no `movement`.
pub fn movement(world: &World) -> Result<Movement, SessionError> {
    world.profile().movement.ok_or_else(|| {
        refuse(
            RefusalCode::TargetUnsupported,
            "keep walkable refused: the World profile has no movement limits (profile movement.max_step), so there is no step to keep; edit without walkable",
        )
    })
}

/// The considered tiles of the active view, by row: each one's committed
/// height, `None` for a tile that is not considered.
struct Grid {
    origin: [i64; 2],
    width: usize,
    heights: Vec<Option<i64>>,
}

impl Grid {
    fn of(plane: &Plane, layer: i32, bounds: [i64; 4], touched: &[[i64; 2]]) -> Option<Self> {
        let [min_x, min_y, width, height] = bounds;
        let size = i64::from(plane.chunk_size);
        let (columns, rows) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
        if size <= 0 || columns == 0 || rows == 0 {
            return None;
        }
        let chunk_of = |x: i64, y: i64| (layer, x.div_euclid(size), y.div_euclid(size));
        let touched: std::collections::BTreeSet<_> =
            touched.iter().map(|&[x, y]| chunk_of(x, y)).collect();
        let mut present = BTreeMap::new();
        let mut heights = Vec::with_capacity(columns.checked_mul(rows)?);
        for row in 0..height {
            for column in 0..width {
                let (x, y) = (min_x.checked_add(column)?, min_y.checked_add(row)?);
                let key = chunk_of(x, y);
                let considered = *present.entry(key).or_insert_with(|| {
                    plane
                        .chunks
                        .get(&key)
                        .is_some_and(|chunk| chunk.has_content() || touched.contains(&key))
                });
                heights.push(if considered {
                    crate::heights::cell_height(plane, layer, x, y).map(i64::from)
                } else {
                    None
                });
            }
        }
        Some(Self {
            origin: [min_x, min_y],
            width: columns,
            heights,
        })
    }

    /// The index of tile `[x, y]`, when it is in the grid.
    fn index(&self, [x, y]: [i64; 2]) -> Option<usize> {
        let column = usize::try_from(x.checked_sub(self.origin[0])?).ok()?;
        let row = usize::try_from(y.checked_sub(self.origin[1])?).ok()?;
        (column < self.width)
            .then(|| row.checked_mul(self.width)?.checked_add(column))
            .flatten()
            .filter(|index| *index < self.heights.len())
    }

    /// The considered side neighbours of tile `index`.
    fn neighbours(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        let column = index % self.width;
        [
            (column + 1 < self.width).then(|| index + 1),
            (column > 0).then(|| index - 1),
            index.checked_add(self.width),
            index.checked_sub(self.width),
        ]
        .into_iter()
        .flatten()
        .filter(|next| self.heights.get(*next).is_some_and(Option::is_some))
    }

    /// For every tile of `through`, the largest `value(u) - step × d(tile,
    /// u)` over the `sources` `u` that reach it, `d` counted along paths
    /// whose every tile but `u` is one of `through`: `None` where no source
    /// reaches. Dijkstra's order on the value, as every edge lowers it by
    /// the same `step`.
    fn reach(&self, sources: &[(usize, i64)], step: i64, through: &[bool]) -> Vec<Option<i64>> {
        let mut best: Vec<Option<i64>> = vec![None; self.heights.len()];
        let mut queue = BinaryHeap::new();
        for &(index, value) in sources {
            if best[index].is_none_or(|known| value > known) {
                best[index] = Some(value);
                queue.push((value, index));
            }
        }
        while let Some((value, index)) = queue.pop() {
            if best[index] != Some(value) {
                continue;
            }
            let next_value = value.saturating_sub(step);
            for next in self.neighbours(index).filter(|next| through[*next]) {
                if best[next].is_none_or(|known| next_value > known) {
                    best[next] = Some(next_value);
                    queue.push((next_value, next));
                }
            }
        }
        best
    }
}

/// The part of the active view `bounds` a keep reads: the changed cells
/// `cells` and their side neighbours, as `[min_x, min_y, width, height]`;
/// `None` without a cell in the view.
fn reach_bounds(bounds: [i64; 4], cells: &[[i64; 2]]) -> Option<[i64; 4]> {
    let [view_x, view_y, width, height] = bounds;
    let (view_right, view_bottom) = (
        view_x.checked_add(width)?.checked_sub(1)?,
        view_y.checked_add(height)?.checked_sub(1)?,
    );
    let (mut low, mut high) = ([i64::MAX; 2], [i64::MIN; 2]);
    for &[x, y] in cells {
        low = [low[0].min(x), low[1].min(y)];
        high = [high[0].max(x), high[1].max(y)];
    }
    let left = low[0].saturating_sub(1).max(view_x);
    let top = low[1].saturating_sub(1).max(view_y);
    let right = high[0].saturating_add(1).min(view_right);
    let bottom = high[1].saturating_add(1).min(view_bottom);
    (left <= right && top <= bottom).then(|| {
        [
            left,
            top,
            right.saturating_sub(left).saturating_add(1),
            bottom.saturating_sub(top).saturating_add(1),
        ]
    })
}

/// `changes`, the cells a height edit's own rule changes on `layer` of
/// `plane` (each with its height before and the rule's new height, all in
/// the active view of `catalog` and in chunks that exist), kept walkable
/// under `movement` and within `grant` (the module's rule): the cells it
/// still changes, with their clamped heights, in the same order. A cell is
/// only ever moved part of the way the rule moves it, never the other way.
#[must_use]
pub fn keep(
    plane: &Plane,
    catalog: &PreviewCatalog,
    layer: i32,
    grant: HeightGrant,
    movement: Movement,
    changes: &[HeightChange],
) -> Vec<HeightChange> {
    let step = i64::from(movement.max_step);
    let cells: Vec<[i64; 2]> = changes.iter().map(|(at, _, _)| *at).collect();
    // Only the changed cells and their side neighbours are ever read.
    let Some(grid) = reach_bounds(catalog.view().2, &cells)
        .and_then(|bounds| Grid::of(plane, layer, bounds, &cells))
    else {
        return Vec::new();
    };
    let (min, max) = (i64::from(grant.min), i64::from(grant.max));
    // Each change's tile index, and per tile whether it is still changed
    // (not held) and the heights the rule allows it: in the range, from
    // its height before to the rule's new height.
    let mut indices = Vec::with_capacity(changes.len());
    let mut moving = vec![false; grid.heights.len()];
    let mut allowed = vec![(min, max); grid.heights.len()];
    for &(at, before, after) in changes {
        // Every change is a cell of the view in a chunk that exists, and
        // its chunk is touched, so considered; a change that were not would
        // be held.
        let index = grid
            .index(at)
            .filter(|index| grid.heights[*index].is_some());
        if let Some(index) = index {
            moving[index] = true;
            let (before, after) = (i64::from(before), i64::from(after));
            allowed[index] = (min.max(before.min(after)), max.min(before.max(after)));
        }
        indices.push(index);
    }
    loop {
        hold_pinned(&grid, &mut moving, &allowed, step);
        // Only unchanged tiles beside a changed one can bound anything.
        let sources: Vec<(usize, i64)> = (0..grid.heights.len())
            .filter(|index| moving[*index])
            .flat_map(|index| grid.neighbours(index))
            .filter(|next| !moving[*next])
            .filter_map(|next| grid.heights[next].map(|height| (next, height)))
            .collect();
        let low = grid.reach(&sources, step, &moving);
        let negated: Vec<(usize, i64)> = sources
            .iter()
            .map(|&(index, height)| (index, height.saturating_neg()))
            .collect();
        let high = grid.reach(&negated, step, &moving);
        // Each changed tile's clamped height, or `None` when its interval is
        // empty.
        let mut clamped: BTreeMap<usize, Option<i64>> = BTreeMap::new();
        for (index, (_, _, after)) in indices.iter().zip(changes) {
            let Some(index) = *index else { continue };
            if !moving[index] {
                continue;
            }
            let (least, most) = allowed[index];
            let lowest = low[index].map_or(least, |bound| bound.max(least));
            let highest = high[index].map_or(most, |bound| bound.saturating_neg().min(most));
            clamped.insert(
                index,
                (lowest <= highest).then(|| i64::from(*after).clamp(lowest, highest)),
            );
        }
        let empty: Vec<usize> = clamped
            .iter()
            .filter(|(_, height)| height.is_none())
            .map(|(index, _)| *index)
            .collect();
        // Held first, of the cells with an empty interval: those at a steep
        // edge of the ground as it is (a cliff's edge). Holding them can
        // make room for the cells behind them, whose intervals were empty
        // only through them. Only when there are none are all the cells
        // with an empty interval held. (Cells whose own unchanged
        // neighbours already leave no height were held above.)
        let first: Vec<usize> = empty
            .iter()
            .copied()
            .filter(|&index| at_cliff(&grid, index, step))
            .collect();
        let mut held = if first.is_empty() { empty } else { first };
        // Once no interval is empty, both cells of every pair of changed
        // side neighbours still more than `k` apart are held.
        if held.is_empty() {
            for (&index, height) in &clamped {
                let Some(height) = *height else { continue };
                if grid.neighbours(index).any(|next| {
                    clamped.get(&next).is_some_and(|other| {
                        other.is_some_and(|other| {
                            (height - other).unsigned_abs() > step.unsigned_abs()
                        })
                    })
                }) {
                    held.push(index);
                }
            }
        }
        if held.is_empty() {
            return indices
                .iter()
                .zip(changes)
                .filter_map(|(index, &(at, before, _))| {
                    let after = (*clamped.get(&(*index)?)?)?;
                    let after = i32::try_from(after).ok()?;
                    (after != before).then_some((at, before, after))
                })
                .collect();
        }
        for index in held {
            moving[index] = false;
        }
    }
}

/// Holds every changed tile that its unchanged side neighbours alone pin:
/// no height its rule `allowed` it is within `step` of each of them. A held
/// tile counts as unchanged, so its changed neighbours are looked at again,
/// until none is pinned. Each tile is held once, so this is linear.
fn hold_pinned(grid: &Grid, moving: &mut [bool], allowed: &[(i64, i64)], step: i64) {
    let mut waiting: Vec<usize> = (0..grid.heights.len())
        .filter(|index| moving[*index])
        .collect();
    while let Some(index) = waiting.pop() {
        if !moving[index] {
            continue;
        }
        let (mut lowest, mut highest) = allowed[index];
        for next in grid.neighbours(index).filter(|next| !moving[*next]) {
            if let Some(height) = grid.heights[next] {
                lowest = lowest.max(height.saturating_sub(step));
                highest = highest.min(height.saturating_add(step));
            }
        }
        if lowest > highest {
            moving[index] = false;
            waiting.extend(grid.neighbours(index).filter(|next| moving[*next]));
        }
    }
}

/// Whether tile `index` stands at a steep edge of the committed ground: a
/// side neighbour whose height differs from its own by more than `step`.
fn at_cliff(grid: &Grid, index: usize, step: i64) -> bool {
    let Some(own) = grid.heights[index] else {
        return true;
    };
    grid.neighbours(index).any(|next| {
        grid.heights[next].is_some_and(|height| (height - own).unsigned_abs() > step.unsigned_abs())
    })
}

/// How keeping an edit walkable changed what its own rule would do:
/// `eased` cells it still changes to another height than the rule's,
/// `held` cells it leaves at their height.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Kept {
    pub eased: usize,
    pub held: usize,
}

impl Kept {
    /// Compares the rule's `unclamped` changes with the walkable `kept`
    /// ones, a subset of them in the same order.
    #[must_use]
    pub fn of(unclamped: &[HeightChange], kept: &[HeightChange]) -> Self {
        let mut rest = kept.iter().peekable();
        let mut counts = Self::default();
        for (at, _, after) in unclamped {
            match rest.peek() {
                Some((kept_at, _, kept_after)) if kept_at == at => {
                    if kept_after != after {
                        counts.eased += 1;
                    }
                    rest.next();
                }
                _ => counts.held += 1,
            }
        }
        counts
    }

    /// The Review note and status words: "kept walkable (steps of at most
    /// 4): 3 cells eased, 1 held at its height".
    #[must_use]
    pub fn words(self, max_step: u32) -> String {
        let cells = |count: usize| if count == 1 { "cell" } else { "cells" };
        let mut words = format!("kept walkable (steps of at most {max_step})");
        match (self.eased, self.held) {
            (0, 0) => words.push_str(": no cell needed easing"),
            (eased, held) => {
                let mut parts = Vec::new();
                if eased > 0 {
                    parts.push(format!("{eased} {} eased", cells(eased)));
                }
                if held > 0 {
                    let its = if held == 1 { "its" } else { "their" };
                    parts.push(format!("{held} {} held at {its} height", cells(held)));
                }
                words.push_str(": ");
                words.push_str(&parts.join(", "));
            }
        }
        words
    }
}

/// The Review note of a `walkable` height edit `action` prepared on
/// `world` under `catalog`: how keeping it walkable changed what its own
/// rule does ([`Kept`]). `None` for any other action, or when either plan
/// is refused.
#[must_use]
pub fn note(world: &World, catalog: &PreviewCatalog, action: &Action) -> Option<String> {
    let both = |plan: &dyn Fn(bool) -> Result<Vec<HeightChange>, SessionError>| {
        Some((plan(false).ok()?, plan(true).ok()?))
    };
    let (unclamped, kept) = match action {
        Action::AdjustHeights {
            plane,
            layer,
            cells,
            amount,
            walkable: true,
            ..
        } => both(&|walkable| {
            crate::sculpt::plan(world, catalog, plane, *layer, cells, *amount, walkable)
        })?,
        Action::FlattenHeights {
            plane,
            layer,
            cells,
            target,
            walkable: true,
            ..
        } => both(&|walkable| {
            crate::sculpt::flatten_plan(world, catalog, plane, *layer, cells, *target, walkable)
        })?,
        Action::SmoothHeights {
            plane,
            layer,
            cells,
            kernel,
            walkable: true,
            ..
        } => both(&|walkable| {
            crate::sculpt::smooth_plan(world, catalog, plane, *layer, cells, *kernel, walkable)
                .map(|(changes, _)| changes)
        })?,
        _ => return None,
    };
    let max_step = world.profile().movement?.max_step;
    let words = Kept::of(&unclamped, &kept).words(max_step);
    Some(format!("K{}.", &words[1..]))
}

#[cfg(test)]
mod tests {
    use super::Kept;

    #[test]
    fn kept_counts_eased_and_held_cells() {
        let unclamped = [([0, 0], 0, 8), ([1, 0], 0, 8), ([2, 0], 0, 8)];
        let kept = [([0, 0], 0, 4), ([2, 0], 0, 8)];
        let counts = Kept::of(&unclamped, &kept);
        assert_eq!(counts, Kept { eased: 1, held: 1 });
        assert_eq!(
            counts.words(4),
            "kept walkable (steps of at most 4): 1 cell eased, 1 cell held at its height"
        );
        assert_eq!(
            Kept::default().words(12),
            "kept walkable (steps of at most 12): no cell needed easing"
        );
        assert_eq!(
            Kept { eased: 0, held: 2 }.words(0),
            "kept walkable (steps of at most 0): 2 cells held at their height"
        );
    }
}
