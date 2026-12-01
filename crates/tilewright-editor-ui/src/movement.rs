// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Slope and fall marks: how the profile's movement limits judge the side
//! edges of the tiles in view, for the height tint's marks, its legend and
//! the inspector. The rule is World's reference rule (FORMAT.md section
//! 5.1), and every edge is judged by World's own
//! [`tilewright_source::Movement::edges`]: nothing here decides which edges
//! are judged or how. An edge with a tile in a missing or empty chunk is not
//! judged, and a profile without `movement` judges nothing.
//!
//! Each judged edge is a step both ways, or a fall from its higher tile and
//! blocked from its lower one. The edges are recomputed from the shown
//! World whenever they are asked for, like the tint itself, so an edit (in
//! the edited chunk, along its borders, or a chunk becoming empty or
//! gaining content) shows at once.
use std::collections::BTreeMap;
use tilewright_source::{Chunk, Move, Movement, Plane};

/// A side of a tile, by the plane direction of its neighbour.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Side {
    /// The neighbour at `x + 1`.
    PlusX,
    /// The neighbour at `x - 1`.
    MinusX,
    /// The neighbour at `y + 1`.
    PlusY,
    /// The neighbour at `y - 1`.
    MinusY,
}

impl Side {
    /// Every side, in the order [`Sides`] holds them.
    pub const ALL: [Self; 4] = [Self::PlusX, Self::MinusX, Self::PlusY, Self::MinusY];

    /// The index of this side in [`Sides`].
    pub const fn index(self) -> usize {
        match self {
            Self::PlusX => 0,
            Self::MinusX => 1,
            Self::PlusY => 2,
            Self::MinusY => 3,
        }
    }

    /// The side's name in the inspector: `x+1`, `x-1`, `y+1` or `y-1`.
    pub const fn label(self) -> &'static str {
        match self {
            Self::PlusX => "x+1",
            Self::MinusX => "x-1",
            Self::PlusY => "y+1",
            Self::MinusY => "y-1",
        }
    }

    /// The neighbour of tile `at` across this side; `None` past the
    /// 64-bit plane.
    pub fn neighbour(self, [x, y]: [i64; 2]) -> Option<[i64; 2]> {
        Some(match self {
            Self::PlusX => [x.checked_add(1)?, y],
            Self::MinusX => [x.checked_sub(1)?, y],
            Self::PlusY => [x, y.checked_add(1)?],
            Self::MinusY => [x, y.checked_sub(1)?],
        })
    }
}

/// How the move from a tile across each side is judged, indexed by
/// [`Side::index`]: `None` where the edge is not judged.
pub type Sides = [Option<Move>; 4];

/// Whether a move is a mark: blocked or a fall. Steps are not marked.
pub const fn is_mark(judged: Option<Move>) -> bool {
    matches!(judged, Some(Move::Blocked | Move::Fall(_)))
}

/// The judged sides of every tile of `bounds` (`[min_x, min_y, width,
/// height]`, as the preview catalog's view) on `layer` of `plane`, under
/// `movement`: only tiles with at least one judged side are listed. Edges
/// to tiles just outside `bounds` are judged too, so a tile on the view's
/// border shows its edge to the tile beyond it.
///
/// The edges are World's [`Movement::edges`] over a plane made of the
/// chunks of `bounds` grown by one tile, copied without what World's rule
/// does not read: their source path, and objects past the first (the rule
/// asks only whether a chunk has one, through [`Chunk::has_content`]). So
/// the cost is that of the chunks the view touches, never of the plane.
pub fn judged_sides(
    movement: Option<Movement>,
    plane: &Plane,
    layer: i32,
    bounds: [i64; 4],
) -> BTreeMap<[i64; 2], Sides> {
    let mut sides = BTreeMap::new();
    let Some(movement) = movement else {
        return sides;
    };
    let [min_x, min_y, width, height] = bounds;
    let size = i64::from(plane.chunk_size);
    if size <= 0 || width <= 0 || height <= 0 {
        return sides;
    }
    let max_x = min_x.saturating_add(width - 1);
    let max_y = min_y.saturating_add(height - 1);
    let inside = |[x, y]: [i64; 2]| (min_x..=max_x).contains(&x) && (min_y..=max_y).contains(&y);
    let chunk_range = |min: i64, max: i64| {
        (
            min.saturating_sub(1).div_euclid(size),
            max.saturating_add(1).div_euclid(size),
        )
    };
    let columns = chunk_range(min_x, max_x);
    let rows = chunk_range(min_y, max_y);
    let mut near = Plane {
        id: plane.id.clone(),
        title: None,
        kind: plane.kind,
        chunk_size: plane.chunk_size,
        default_zone: None,
        canonical: String::new(),
        zones: BTreeMap::new(),
        anchors: BTreeMap::new(),
        stairwells: BTreeMap::new(),
        chunks: BTreeMap::new(),
    };
    for cx in columns.0..=columns.1 {
        for (key, chunk) in plane
            .chunks
            .range((layer, cx, rows.0)..=(layer, cx, rows.1))
        {
            near.chunks.insert(*key, judged_copy(chunk));
        }
    }
    for edge in movement.edges(&near, layer) {
        let along_x = edge.b[0] != edge.a[0];
        let (from_a, from_b) = if along_x {
            (Side::PlusX, Side::MinusX)
        } else {
            (Side::PlusY, Side::MinusY)
        };
        if inside(edge.a) {
            sides.entry(edge.a).or_insert([None; 4])[from_a.index()] = Some(edge.a_to_b);
        }
        if inside(edge.b) {
            sides.entry(edge.b).or_insert([None; 4])[from_b.index()] = Some(edge.b_to_a);
        }
    }
    sides
}

/// A copy of `chunk` with what [`Movement::edges`] reads: its heights, its
/// grids and whether it holds an object.
fn judged_copy(chunk: &Chunk) -> Chunk {
    Chunk {
        path: String::new(),
        ground: chunk.ground.clone(),
        heights: chunk.heights.clone(),
        zones: chunk.zones.clone(),
        objects: chunk.objects.iter().take(1).cloned().collect(),
    }
}

/// The tiles of `sides` with a mark (a blocked or fall side), with their
/// sides.
pub fn marks(sides: &BTreeMap<[i64; 2], Sides>) -> BTreeMap<[i64; 2], Sides> {
    sides
        .iter()
        .filter(|(_, judged)| judged.iter().any(|side| is_mark(*side)))
        .map(|(at, judged)| (*at, *judged))
        .collect()
}

/// The largest count of falls among `sides`, or `None` without a fall.
pub fn largest_fall(sides: &BTreeMap<[i64; 2], Sides>) -> Option<u32> {
    sides
        .values()
        .flatten()
        .filter_map(|side| match side {
            Some(Move::Fall(count)) => Some(*count),
            _ => None,
        })
        .max()
}

/// How one side reads in the inspector: `step`, `blocked`, `fall 2`, or
/// `none` where the edge is not judged.
pub fn side_text(judged: Option<Move>) -> String {
    match judged {
        None => "none".into(),
        Some(Move::Step) => "step".into(),
        Some(Move::Blocked) => "blocked".into(),
        Some(Move::Fall(count)) => format!("fall {count}"),
    }
}

/// The inspector's movement lines for a tile with `sides`: one per axis,
/// "Moves x+1 step, x-1 fall 2", or one line when no side is judged.
/// `None` without `movement` in the profile (the legend says so instead).
pub fn inspector_lines(movement: Option<Movement>, sides: Option<&Sides>) -> Vec<String> {
    if movement.is_none() {
        return Vec::new();
    }
    let Some(sides) = sides.filter(|sides| sides.iter().any(Option::is_some)) else {
        return vec!["Moves: none judged here".into()];
    };
    [[Side::PlusX, Side::MinusX], [Side::PlusY, Side::MinusY]]
        .into_iter()
        .map(|[first, second]| {
            format!(
                "Moves {} {}, {} {}",
                first.label(),
                side_text(sides[first.index()]),
                second.label(),
                side_text(sides[second.index()]),
            )
        })
        .collect()
}

/// Says the profile has no `movement`, so nothing is marked: shown once,
/// in the height tint's legend.
pub const NO_MOVEMENT: &str = "No marks: no profile movement";
/// Says what the two marks mean.
pub const MARK_KEY: &str = "Edge light: fall; dark: blocked";
/// Says no edge in view is blocked or a fall.
pub const NO_MARKS: &str = "No blocked edges or falls in view";

/// The legend lines about the marks for the tiles in view with `sides`:
/// [`NO_MOVEMENT`] without `movement`; otherwise the profile's limits, then
/// [`MARK_KEY`] whenever a side in view is blocked or a fall (a blocked
/// side can be on the view's border with its fall just beyond it), and the
/// largest fall in view when one is; or [`NO_MARKS`].
pub fn legend(movement: Option<Movement>, sides: &BTreeMap<[i64; 2], Sides>) -> Vec<String> {
    let Some(movement) = movement else {
        return vec![NO_MOVEMENT.into()];
    };
    let mut rows = vec![format!(
        "Max step {}, fall unit {}",
        movement.max_step, movement.fall_unit
    )];
    let marked = sides
        .values()
        .any(|judged| judged.iter().any(|side| is_mark(*side)));
    if !marked {
        rows.push(NO_MARKS.into());
        return rows;
    }
    rows.push(MARK_KEY.into());
    if let Some(fall) = largest_fall(sides) {
        rows.push(format!("Largest fall in view: {fall}"));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use tilewright_source::{Grid, PlaneKind};

    const RULE: Movement = Movement {
        max_step: 12,
        fall_unit: 50,
    };

    fn chunk(heights: &[(usize, i32)]) -> Chunk {
        let mut all = vec![0; 32 * 32];
        for (index, height) in heights {
            all[*index] = *height;
        }
        Chunk {
            path: "chunk".into(),
            ground: Vec::new(),
            heights: all,
            zones: Grid {
                palette: Vec::new(),
                cells: vec![0; 32 * 32],
            },
            objects: Vec::new(),
        }
    }

    fn plane(chunks: Vec<((i32, i64, i64), Chunk)>) -> Plane {
        Plane {
            id: "main".into(),
            title: None,
            kind: PlaneKind::Shared,
            chunk_size: 32,
            default_zone: None,
            canonical: String::new(),
            zones: BTreeMap::new(),
            anchors: BTreeMap::new(),
            stairwells: BTreeMap::new(),
            chunks: chunks.into_iter().collect(),
        }
    }

    #[test]
    fn a_cliff_is_a_fall_from_the_top_and_blocked_from_below() {
        // Tile (3, 0) is 120 high; its neighbours are 0.
        let plane = plane(vec![((0, 0, 0), chunk(&[(3, 120)]))]);
        let sides = judged_sides(Some(RULE), &plane, 0, [2, 0, 3, 2]);
        assert_eq!(
            sides[&[3, 0]],
            [
                Some(Move::Fall(3)),
                Some(Move::Fall(3)),
                Some(Move::Fall(3)),
                None
            ],
            "y-1 is in a missing chunk"
        );
        assert_eq!(sides[&[2, 0]][Side::PlusX.index()], Some(Move::Blocked));
        assert_eq!(sides[&[4, 0]][Side::MinusX.index()], Some(Move::Blocked));
        assert_eq!(sides[&[3, 1]][Side::MinusY.index()], Some(Move::Blocked));
        assert_eq!(sides[&[2, 1]], [Some(Move::Step); 4]);
        assert_eq!(marks(&sides).len(), 4);
        assert_eq!(largest_fall(&sides), Some(3));
        // Only tiles of the bounds are listed, judged to just outside them.
        assert!(
            sides
                .keys()
                .all(|[x, y]| (2..5).contains(x) && (0..2).contains(y))
        );
        assert_eq!(sides[&[4, 1]][Side::PlusX.index()], Some(Move::Step));
    }

    #[test]
    fn edges_across_chunk_borders_are_judged_only_between_chunks_with_content() {
        let raised = chunk(&[(0, 40)]);
        let mut empty = chunk(&[]);
        empty.heights.clear();
        let plane = plane(vec![
            ((0, 0, 0), raised),
            ((0, -1, 0), chunk(&[(31, 40)])),
            ((0, 0, -1), empty),
        ]);
        let sides = judged_sides(Some(RULE), &plane, 0, [-1, -1, 2, 2]);
        // (0, 0) and (-1, 0) are level; (0, -1) is in an empty chunk.
        assert_eq!(
            sides[&[0, 0]],
            [
                Some(Move::Fall(1)),
                Some(Move::Step),
                Some(Move::Fall(1)),
                None
            ]
        );
        assert_eq!(sides[&[-1, 0]][Side::PlusX.index()], Some(Move::Step));
        assert!(!sides.contains_key(&[0, -1]) && !sides.contains_key(&[-1, -1]));
    }

    #[test]
    fn no_movement_judges_nothing_and_says_so_once() {
        let plane = plane(vec![((0, 0, 0), chunk(&[(3, 120)]))]);
        assert!(judged_sides(None, &plane, 0, [0, 0, 8, 6]).is_empty());
        assert_eq!(legend(None, &BTreeMap::new()), [NO_MOVEMENT]);
        assert!(inspector_lines(None, None).is_empty());
    }

    #[test]
    fn legend_and_inspector_lines() {
        let plane = plane(vec![((0, 0, 0), chunk(&[(3, 120)]))]);
        let sides = judged_sides(Some(RULE), &plane, 0, [0, 0, 8, 6]);
        assert_eq!(
            legend(Some(RULE), &sides),
            [
                "Max step 12, fall unit 50",
                MARK_KEY,
                "Largest fall in view: 3"
            ]
        );
        assert_eq!(
            legend(Some(RULE), &BTreeMap::new()),
            ["Max step 12, fall unit 50", NO_MARKS]
        );
        assert_eq!(
            inspector_lines(Some(RULE), sides.get(&[3, 0])),
            ["Moves x+1 fall 3, x-1 fall 3", "Moves y+1 fall 3, y-1 none"]
        );
        assert_eq!(
            inspector_lines(Some(RULE), sides.get(&[2, 0])),
            ["Moves x+1 blocked, x-1 step", "Moves y+1 step, y-1 none"]
        );
        assert_eq!(
            inspector_lines(Some(RULE), None),
            ["Moves: none judged here"]
        );
    }

    #[test]
    fn a_blocked_side_on_the_border_keys_the_legend_without_a_fall() {
        // Tile (5, 0) is 40 high, just beyond the view: (4, 0) is blocked
        // toward it, and the fall is out of view.
        let plane = plane(vec![((0, 0, 0), chunk(&[(5, 40)]))]);
        let rule = Movement {
            max_step: 12,
            fall_unit: 10,
        };
        let sides = judged_sides(Some(rule), &plane, 0, [0, 0, 5, 4]);
        assert_eq!(marks(&sides).len(), 1);
        assert_eq!(sides[&[4, 0]][Side::PlusX.index()], Some(Move::Blocked));
        assert_eq!(largest_fall(&sides), None);
        assert_eq!(
            legend(Some(rule), &sides),
            ["Max step 12, fall unit 10", MARK_KEY]
        );
    }

    #[test]
    fn a_view_ending_on_a_chunk_border_judges_the_edge_to_the_next_chunk() {
        // Tiles 32 and -33 are in the next chunks, raised; the views end at
        // tile 31 or start at tile -32, the last and first tiles of theirs.
        let plane = plane(vec![
            ((0, 0, 0), chunk(&[(0, 40)])),
            ((0, 0, 1), chunk(&[(0, 40)])),
            ((0, 1, 0), chunk(&[(32, 40)])),
            ((0, -1, 0), chunk(&[(5 * 32 + 5, 40)])),
            ((0, -2, 0), chunk(&[(31, 40)])),
        ]);
        let sides = judged_sides(Some(RULE), &plane, 0, [24, 24, 8, 8]);
        assert_eq!(sides[&[31, 31]][Side::PlusY.index()], Some(Move::Step));
        assert_eq!(sides[&[31, 31]][Side::PlusX.index()], Some(Move::Step));
        let along_x = judged_sides(Some(RULE), &plane, 0, [24, 0, 8, 2]);
        assert_eq!(along_x[&[31, 1]][Side::PlusX.index()], Some(Move::Blocked));
        let along_y = judged_sides(Some(RULE), &plane, 0, [0, 24, 2, 8]);
        assert_eq!(along_y[&[0, 31]][Side::PlusY.index()], Some(Move::Blocked));
        let before = judged_sides(Some(RULE), &plane, 0, [-32, 0, 4, 2]);
        assert_eq!(before[&[-32, 0]][Side::MinusX.index()], Some(Move::Blocked));
    }

    #[test]
    fn extreme_bounds_neither_overflow_nor_panic() {
        let plane = plane(vec![((0, 0, 0), chunk(&[(0, i32::MAX), (1, i32::MIN)]))]);
        for bounds in [
            [i64::MAX - 1, i64::MAX - 1, 4, 4],
            [i64::MIN, i64::MIN, 4, 4],
            [0, 0, 0, 4],
            [0, 0, -1, 4],
        ] {
            assert!(judged_sides(Some(RULE), &plane, 0, bounds).is_empty());
        }
        let sides = judged_sides(Some(RULE), &plane, 0, [0, 0, 2, 1]);
        assert_eq!(sides[&[0, 0]][0], Some(Move::Fall(85_899_346)));
        assert_eq!(sides[&[1, 0]][1], Some(Move::Blocked));
    }
}
