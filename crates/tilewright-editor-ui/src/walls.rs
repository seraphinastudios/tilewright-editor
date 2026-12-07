// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The wall pieces of a styled road (`draw_road` with a style's `walls`;
//! `decisions/0020-road-walls.md`, `docs/ENGINE.md`, "Draw road"). The
//! rules are part of what a recorded `draw_road` step means, so they are
//! frozen here for that kind:
//!
//! - **The wall's line** is [`path`]: between each pair of consecutive
//!   points the 4-connected line ([`line`]), every step one tile along x
//!   or along y, never both, so consecutive tiles always share a side.
//!   Bresenham's diagonal steps would leave tiles that touch only at a
//!   corner, and pieces there would not join. Each line is traced from its
//!   canonical end, so a wall redrawn backwards covers the same tiles. The
//!   wall's tiles are the distinct tiles of the line; the wall lies on the
//!   road's centre line, which a style with walls draws with a radius of
//!   at least 1, so every wall tile is a centre tile.
//! - **The mask** of a wall tile is [`mask`]: the sum of the sides (north
//!   [`NORTH`] = 1, toward y − 1; east [`EAST`] = 2, toward x + 1; south
//!   [`SOUTH`] = 4, toward y + 1; west [`WEST`] = 8, toward x − 1) whose
//!   neighbour is a wall tile of the same road. At the line's two ends (its
//!   first and its last tile) a side also counts when its neighbour holds
//!   an existing piece of the same style, wherever that tile is, so a wall
//!   continued from another, in the same view or across a window border,
//!   joins it. Masks are plane directions only: they do not depend on the
//!   projection.
//! - **Re-orienting** (owner, 2026-12-06): an existing piece of the style
//!   on one of the line's two end tiles (which is then skipped) or on a
//!   tile beside one, whose mask the new wall changes (its sides toward
//!   existing pieces, before; after, also toward the new wall's tiles for
//!   a piece at an end, and toward the end tiles only for a piece beside
//!   one, since no other wall tile joins it back), and whose tile is in
//!   the active view (owner, 2026-12-07), is turned into the
//!   style's piece for its new mask, when that is another prototype, in
//!   place: its uid, fields, inventory and place in its stack stay. No
//!   other existing piece is ever changed.
//! - **Skipping.** A wall tile that already holds one of the style's
//!   pieces (any of the table's prototypes, as a top-level object) gets no
//!   new piece, so a redrawn wall does not stack pieces. It still counts
//!   for its neighbours' masks.
//! - **Pieces** go on every other wall tile, in increasing `[x, y]` order,
//!   each the table's prototype for its mask, on top of the tile's stack
//!   with a new uid, as a placement writes one. More than
//!   [`MAXIMUM_WALL_PIECES`] placed and re-oriented together refuse the
//!   whole road.
use std::collections::{BTreeMap, BTreeSet};

use tilewright_source::World;

use crate::session::refusal::refuse;
use crate::{RefusalCode, SessionError};

/// The side toward y − 1.
pub const NORTH: u8 = 1;
/// The side toward x + 1.
pub const EAST: u8 = 2;
/// The side toward y + 1.
pub const SOUTH: u8 = 4;
/// The side toward x − 1.
pub const WEST: u8 = 8;

/// Most wall pieces one road places: measured against World's work limit
/// (`decisions/0020-road-walls.md`, "The cap"), as `remove_objects`'
/// own cap is.
pub const MAXIMUM_WALL_PIECES: usize = 1024;

/// Each side's bit and the offset to its neighbour, in mask order.
const SIDES: [(u8, [i64; 2]); 4] = [
    (NORTH, [0, -1]),
    (EAST, [1, 0]),
    (SOUTH, [0, 1]),
    (WEST, [-1, 0]),
];

/// The 4-connected line from `from` to `to`, both included, in order
/// from `from` (frozen). It is traced from the canonical end, the smaller
/// of the two in `[x, y]` order, and reversed when that is `to`, so the
/// line from `a` to `b` and the line from `b` to `a` have the same tiles
/// and a wall redrawn backwards lands on its own pieces. From the
/// canonical end, with `dx` and `dy` the distances along each axis and
/// `i`, `j` the steps taken so far along each, the next step is along x
/// when `(2i + 1)·dy ≤ (2j + 1)·dx`, and along y otherwise: the line steps
/// along the axis whose next tile border the straight line from centre to
/// centre crosses first, and along x when it crosses both at once (a
/// corner). It has `dx + dy + 1` tiles.
///
/// # Errors
/// [`RefusalCode::InputBudget`] for a line of more than
/// [`crate::corridor::MAXIMUM_SEGMENT`] steps along either axis, as the
/// road's own line is bounded.
pub fn line(from: [i64; 2], to: [i64; 2]) -> Result<Vec<[i64; 2]>, SessionError> {
    if crate::corridor::steps(from, to) > u128::from(crate::corridor::MAXIMUM_SEGMENT) {
        return Err(refuse(
            RefusalCode::InputBudget,
            &format!(
                "the wall from ({}, {}) to ({}, {}) is longer than {} cells",
                from[0],
                from[1],
                to[0],
                to[1],
                crate::corridor::MAXIMUM_SEGMENT
            ),
        ));
    }
    if to < from {
        let mut cells = traced(to, from);
        cells.reverse();
        return Ok(cells);
    }
    Ok(traced(from, to))
}

/// The 4-connected line traced from `from` to `to` (see [`line`]).
fn traced(from: [i64; 2], to: [i64; 2]) -> Vec<[i64; 2]> {
    let [x0, y0] = from.map(i128::from);
    let [x1, y1] = to.map(i128::from);
    let (dx, dy) = ((x1 - x0).abs(), (y1 - y0).abs());
    let (sx, sy) = ((x1 - x0).signum(), (y1 - y0).signum());
    let (mut i, mut j) = (0i128, 0i128);
    let mut cells = Vec::new();
    loop {
        let (x, y) = (x0 + sx * i, y0 + sy * j);
        // Every tile lies between the two ends, so it fits in an i64.
        if let (Ok(cx), Ok(cy)) = (i64::try_from(x), i64::try_from(y)) {
            cells.push([cx, cy]);
        }
        if i == dx && j == dy {
            return cells;
        }
        // Never past an end: with i = dx the left side exceeds the right,
        // and with j = dy it never does (see the module tests).
        if (2 * i + 1) * dy <= (2 * j + 1) * dx {
            i += 1;
        } else {
            j += 1;
        }
    }
}

/// The wall's line along `points` (frozen): the [`line`] of each pair of
/// consecutive points, joined, each joint counted once. A tile can repeat
/// when the road crosses or returns over itself.
///
/// # Errors
/// As [`line`].
pub fn path(points: &[[i64; 2]]) -> Result<Vec<[i64; 2]>, SessionError> {
    let mut cells: Vec<[i64; 2]> = points.first().copied().into_iter().collect();
    for pair in points.windows(2) {
        cells.extend(line(pair[0], pair[1])?.into_iter().skip(1));
    }
    Ok(cells)
}

/// The neighbour of `at` on `side`'s offset, or `None` past the `i64`
/// range (where no tile is).
fn neighbour([x, y]: [i64; 2], [dx, dy]: [i64; 2]) -> Option<[i64; 2]> {
    Some([x.checked_add(dx)?, y.checked_add(dy)?])
}

/// The sides mask of wall tile `at` (frozen): each side whose neighbour is
/// in `wall`, or, when `end`, whose neighbour `joins` (holds an existing
/// piece of the same style).
pub fn mask(
    at: [i64; 2],
    wall: &BTreeSet<[i64; 2]>,
    end: bool,
    joins: impl Fn([i64; 2]) -> bool,
) -> u8 {
    SIDES
        .iter()
        .filter(|(_, offset)| {
            neighbour(at, *offset).is_some_and(|next| wall.contains(&next) || (end && joins(next)))
        })
        .fold(0, |mask, (side, _)| mask | side)
}

/// One piece a road's wall places: its tile, its sides mask and the
/// style's prototype for that mask.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WallPiece<'a> {
    pub at: [i64; 2],
    pub mask: u8,
    pub proto: &'a str,
}

/// An existing piece of the style at or beside one of the wall's ends that the
/// road re-orients (owner, 2026-12-06): the topmost of the style's pieces
/// on tile `at`, at `index` among the tile's objects, with its uid (if it
/// has one), its prototype and render layer now, and its new mask and the
/// style's prototype for it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Reoriented<'a> {
    pub at: [i64; 2],
    pub index: usize,
    pub uid: Option<String>,
    pub from: String,
    pub layer: Option<String>,
    pub mask: u8,
    pub to: &'a str,
}

/// What a road's wall does: the pieces it places, in increasing `[x, y]`
/// order; the existing pieces at or beside its ends it re-orients, in
/// increasing `[x, y]` order; how many of its tiles already held one of
/// the style's pieces (skipped); and how many pieces land on a tile that
/// already holds another object (each is added on top).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WallPlan<'a> {
    pub pieces: Vec<WallPiece<'a>>,
    pub reoriented: Vec<Reoriented<'a>>,
    pub skipped: usize,
    pub occupied: usize,
}

/// The topmost of the style's pieces on a tile: its index among the
/// tile's top-level objects, its uid, prototype and render layer.
#[derive(Clone, Debug)]
struct Found {
    index: usize,
    uid: Option<String>,
    proto: String,
    layer: Option<String>,
}

/// What the top-level objects of a tile are: whether it holds any, and
/// the topmost of them that is one of the style's pieces.
#[derive(Clone, Debug, Default)]
struct Held {
    any: bool,
    piece: Option<Found>,
}

/// The top-level objects on `tiles` of `plane` and spatial `layer` in
/// `world`, reading each chunk once; tiles with none are absent.
fn held(
    world: &World,
    plane: &str,
    layer: i32,
    tiles: &BTreeSet<[i64; 2]>,
    piece: impl Fn(&str) -> bool,
) -> BTreeMap<[i64; 2], Held> {
    let mut found = BTreeMap::new();
    let Some(plane) = world.planes().get(plane) else {
        return found;
    };
    let size = i64::from(plane.chunk_size);
    if size <= 0 {
        return found;
    }
    let chunks: BTreeSet<(i64, i64)> = tiles
        .iter()
        .map(|[x, y]| (x.div_euclid(size), y.div_euclid(size)))
        .collect();
    for (cx, cy) in chunks {
        let Some(chunk) = plane.chunks.get(&(layer, cx, cy)) else {
            continue;
        };
        // Each tile's objects in list order: the stacking order the
        // `index` of an object address counts.
        let mut counts: BTreeMap<[i64; 2], usize> = BTreeMap::new();
        for object in &chunk.objects {
            let Some([lx, ly]) = object.at else { continue };
            let tile = [cx * size + i64::from(lx), cy * size + i64::from(ly)];
            let count = counts.entry(tile).or_default();
            let index = *count;
            *count += 1;
            if !tiles.contains(&tile) {
                continue;
            }
            let entry: &mut Held = found.entry(tile).or_default();
            entry.any = true;
            if piece(&object.proto) {
                entry.piece = Some(Found {
                    index,
                    uid: object.uid.clone(),
                    proto: object.proto.clone(),
                    layer: object.layer.clone(),
                });
            }
        }
    }
    found
}

/// The neighbours of `at` on every side, in mask order.
fn around(at: [i64; 2]) -> impl Iterator<Item = (u8, [i64; 2])> {
    SIDES
        .iter()
        .filter_map(move |(side, offset)| neighbour(at, *offset).map(|next| (*side, next)))
}

/// The wall of a road along `points` on `plane` and `layer` of the
/// committed `world`, with the style's table `pieces` (every mask from 1
/// to 15; see the module documentation).
///
/// # Errors
/// As [`path`]; [`RefusalCode::InputBudget`] for more than
/// [`MAXIMUM_WALL_PIECES`] pieces placed and re-oriented together, naming
/// the counts; [`RefusalCode::Internal`] for a mask the table lacks
/// (never: the catalog reader requires every mask, and no wall tile has
/// mask 0).
pub fn plan<'a>(
    world: &World,
    plane: &str,
    layer: i32,
    points: &[[i64; 2]],
    pieces: &'a BTreeMap<u8, String>,
    in_view: impl Fn([i64; 2]) -> bool,
) -> Result<WallPlan<'a>, SessionError> {
    let line = path(points)?;
    let wall: BTreeSet<[i64; 2]> = line.iter().copied().collect();
    let ends: BTreeSet<[i64; 2]> = line
        .first()
        .into_iter()
        .chain(line.last())
        .copied()
        .collect();
    // The wall's tiles, the tiles beside its ends, and theirs: a piece
    // beside an end is re-oriented from its own neighbours.
    let beside: BTreeSet<[i64; 2]> = ends
        .iter()
        .flat_map(|&end| around(end).map(|(_, next)| next))
        .filter(|next| !wall.contains(next))
        .collect();
    let mut read = wall.clone();
    for &next in &beside {
        read.insert(next);
        read.extend(around(next).map(|(_, far)| far));
    }
    let is_piece = |proto: &str| pieces.values().any(|piece| piece == proto);
    let found = held(world, plane, layer, &read, is_piece);
    let joins = |at: [i64; 2]| found.get(&at).is_some_and(|held| held.piece.is_some());
    let table = |mask: u8| {
        pieces.get(&mask).map(String::as_str).ok_or_else(|| {
            refuse(
                RefusalCode::Internal,
                &format!("road wall: the style has no piece for mask {mask}"),
            )
        })
    };
    let mut plan = WallPlan::default();
    for &at in &wall {
        let here = found.get(&at).cloned().unwrap_or_default();
        if here.piece.is_some() {
            plan.skipped += 1;
            continue;
        }
        let mask = mask(at, &wall, ends.contains(&at), joins);
        if here.any {
            plan.occupied += 1;
        }
        plan.pieces.push(WallPiece {
            at,
            mask,
            proto: table(mask)?,
        });
    }
    // An existing piece at an end (a skipped wall tile) or beside one: its
    // mask before is its sides toward existing pieces (any, hand-placed
    // ones included), after also toward the new wall's tiles that join it.
    let at_ends = ends.iter().copied().filter(|end| joins(*end));
    let touching: BTreeSet<[i64; 2]> = beside.iter().copied().chain(at_ends).collect();
    for &at in &touching {
        // In the active view only (owner, 2026-12-07): a piece outside it
        // still joins the new end piece, read only, but is never written.
        if !in_view(at) {
            continue;
        }
        let Some(piece) = found.get(&at).and_then(|held| held.piece.clone()) else {
            continue;
        };
        // A piece at an end joins every neighbouring wall tile, as a wall
        // tile does; a piece beside an end joins only the end tiles, the
        // only wall tiles that join it back.
        let at_end = ends.contains(&at);
        let (mut before, mut after) = (0u8, 0u8);
        for (side, next) in around(at) {
            if joins(next) {
                before |= side;
                after |= side;
            } else if (at_end && wall.contains(&next)) || ends.contains(&next) {
                after |= side;
            }
        }
        if before == after || after == 0 {
            continue;
        }
        let to = table(after)?;
        if to == piece.proto {
            continue;
        }
        plan.reoriented.push(Reoriented {
            at,
            index: piece.index,
            uid: piece.uid,
            from: piece.proto,
            layer: piece.layer,
            mask: after,
            to,
        });
    }
    let (placed, reoriented) = (plan.pieces.len(), plan.reoriented.len());
    if placed + reoriented > MAXIMUM_WALL_PIECES {
        return Err(refuse(
            RefusalCode::InputBudget,
            &format!(
                "the road's wall would place {placed} pieces and re-orient {reoriented}, more than the {MAXIMUM_WALL_PIECES} one road writes; draw it as shorter roads"
            ),
        ));
    }
    Ok(plan)
}

/// The notes of a wall plan: the occupied-tile warning (ADR 0009's, for
/// wall pieces) first, then how many existing pieces are re-oriented and
/// how many tiles were skipped.
pub fn notes(plan: &WallPlan<'_>) -> Vec<String> {
    let mut lines = Vec::new();
    let total = plan.pieces.len();
    let count = plan.occupied;
    if count > 0 {
        lines.push(format!(
            "Warning: {count} of the {total} new wall piece{} land{} on {} that already hold{} an object; each is added on top.",
            if total == 1 { "" } else { "s" },
            if count == 1 { "s" } else { "" },
            if count == 1 { "a tile" } else { "tiles" },
            if count == 1 { "s" } else { "" },
        ));
    }
    if !plan.reoriented.is_empty() {
        let count = plan.reoriented.len();
        let tiles: Vec<String> = plan
            .reoriented
            .iter()
            .map(|piece| format!("({}, {})", piece.at[0], piece.at[1]))
            .collect();
        lines.push(format!(
            "Re-orients {count} existing wall piece{} of this style at or beside the wall's ends to join it, keeping {} uid, fields and inventory: {}.",
            if count == 1 { "" } else { "s" },
            if count == 1 { "its" } else { "their" },
            tiles.join(", ")
        ));
    }
    if plan.skipped > 0 {
        let skipped = plan.skipped;
        lines.push(format!(
            "{skipped} wall tile{} already hold{} a piece of this style and get{} no new one.",
            if skipped == 1 { "" } else { "s" },
            if skipped == 1 { "s" } else { "" },
            if skipped == 1 { "s" } else { "" },
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::{EAST, NORTH, SOUTH, WEST, line, mask, path};
    use std::collections::BTreeSet;

    fn connected(cells: &[[i64; 2]]) -> bool {
        cells
            .windows(2)
            .all(|pair| (pair[0][0] - pair[1][0]).abs() + (pair[0][1] - pair[1][1]).abs() == 1)
    }

    #[test]
    fn the_line_is_four_connected_and_never_overshoots() {
        for from in [[0, 0], [3, -2], [-5, 7]] {
            for dx in -9i64..=9 {
                for dy in -9i64..=9 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let to = [from[0] + dx, from[1] + dy];
                    let cells = line(from, to).unwrap();
                    assert_eq!(cells.first(), Some(&from));
                    assert_eq!(cells.last(), Some(&to));
                    assert_eq!(
                        cells.len(),
                        usize::try_from(dx.abs() + dy.abs() + 1).unwrap()
                    );
                    assert!(connected(&cells), "{from:?} {to:?} {cells:?}");
                    let (lx, hx) = (from[0].min(to[0]), from[0].max(to[0]));
                    let (ly, hy) = (from[1].min(to[1]), from[1].max(to[1]));
                    assert!(
                        cells
                            .iter()
                            .all(|[x, y]| (lx..=hx).contains(x) && (ly..=hy).contains(y))
                    );
                }
            }
        }
    }

    #[test]
    fn a_line_and_its_reverse_have_the_same_tiles() {
        for dx in -9i64..=9 {
            for dy in -9i64..=9 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (a, b) = ([2, -3], [2 + dx, -3 + dy]);
                let mut back = line(b, a).unwrap();
                back.reverse();
                assert_eq!(line(a, b).unwrap(), back, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn diagonals_are_pinned_staircases_x_first_at_a_corner() {
        assert_eq!(
            line([0, 0], [3, 3]).unwrap(),
            [[0, 0], [1, 0], [1, 1], [2, 1], [2, 2], [3, 2], [3, 3]]
        );
        assert_eq!(
            line([0, 0], [-2, 2]).unwrap(),
            [[0, 0], [0, 1], [-1, 1], [-1, 2], [-2, 2]]
        );
        assert_eq!(
            line([0, 0], [4, 1]).unwrap(),
            [[0, 0], [1, 0], [2, 0], [2, 1], [3, 1], [4, 1]]
        );
        assert_eq!(
            line([0, 0], [1, 3]).unwrap(),
            [[0, 0], [0, 1], [1, 1], [1, 2], [1, 3]]
        );
    }

    #[test]
    fn the_path_joins_segments_counting_each_joint_once() {
        assert_eq!(
            path(&[[0, 0], [2, 0], [2, 2]]).unwrap(),
            [[0, 0], [1, 0], [2, 0], [2, 1], [2, 2]]
        );
    }

    #[test]
    fn masks_of_runs_corners_joins_and_single_tiles() {
        let wall = |cells: &[[i64; 2]]| cells.iter().copied().collect::<BTreeSet<_>>();
        let none = |_: [i64; 2]| false;
        // A single tile joins nothing.
        assert_eq!(mask([0, 0], &wall(&[[0, 0]]), true, none), 0);
        // A straight run along x and along y.
        let row = wall(&[[0, 0], [1, 0], [2, 0]]);
        assert_eq!(mask([0, 0], &row, true, none), EAST);
        assert_eq!(mask([1, 0], &row, false, none), EAST | WEST);
        assert_eq!(mask([2, 0], &row, true, none), WEST);
        let column = wall(&[[0, 0], [0, 1], [0, 2]]);
        assert_eq!(mask([0, 1], &column, false, none), NORTH | SOUTH);
        // A corner.
        let corner = wall(&[[0, 0], [1, 0], [1, 1]]);
        assert_eq!(mask([1, 0], &corner, false, none), WEST | SOUTH);
        // A T and a cross.
        let tee = wall(&[[0, 0], [1, 0], [2, 0], [1, 1]]);
        assert_eq!(mask([1, 0], &tee, false, none), EAST | SOUTH | WEST);
        let cross = wall(&[[1, 0], [0, 1], [1, 1], [2, 1], [1, 2]]);
        assert_eq!(mask([1, 1], &cross, false, none), 15);
        // An existing piece counts only at an end.
        let existing = |at: [i64; 2]| at == [-1, 0];
        assert_eq!(mask([0, 0], &row, true, existing), EAST | WEST);
        assert_eq!(mask([0, 0], &row, false, existing), EAST);
    }
}
