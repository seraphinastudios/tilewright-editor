// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Which tiles an object's art can reach, for culling a view by what it
//! draws rather than by head tiles (ADR 0021).
//!
//! This decides only which objects are handed to the shared renderer; it
//! never places, orders or picks anything. It follows the renderer's
//! documented anchors: standing art has its bottom centre at the front of
//! its footprint (the front corner in isometric projection, the middle of
//! the front edge top-down), moved by `offset_px` and scaled about that
//! point, and raised by its tile's height and `z`; isometric ground art is
//! centred on its diamond with its bottom `(tile_height - 1) / 2` pixels
//! below the centre; top-down ground covers its footprint. An object is
//! drawn when its footprint meets the view's tiles or its art's rectangle
//! overlaps the area those tiles cover on screen; art that only touches
//! that area's edge is not. That area is taken at height 0: the heights of
//! the view's own tiles are not counted, only the object's own lift.

use tilewright_render_world::{Anchor, Projection};

/// The most tiles beyond a view's bounds, on any side, that the chunk scan
/// reaches for objects whose art may reach in. Art reaching further from
/// its footprint than this is drawn when its head tile is within this
/// margin of the view, not beyond.
pub const MAXIMUM_REACH_TILES: i64 = 256;
/// Offsets in tiles are clamped to this, far beyond any reach counted, so
/// nothing overflows.
const CLAMP_TILES: f64 = 2048.0;

/// An object's art: the anchor and the footprint it is drawn with, and
/// the rectangle its art covers relative to the anchor point in art
/// pixels at zoom 1, `[left, top, right, bottom]` (screen axes, y down).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Art {
    pub anchor: Anchor,
    pub footprint: [u16; 2],
    pub rect: [f64; 4],
}

impl Art {
    /// Art of `width` by `height` pixels drawn with `offset` and `scale`,
    /// as the renderer places it: centred on the anchor point horizontally,
    /// its bottom on it, scaled about it, then moved by `offset`.
    pub fn new(
        anchor: Anchor,
        footprint: [u16; 2],
        size: (u32, u32),
        offset: [f32; 2],
        scale: [f32; 2],
    ) -> Self {
        let width = f64::from(size.0) * f64::from(scale[0]);
        let height = f64::from(size.1) * f64::from(scale[1]);
        let (dx, dy) = (f64::from(offset[0]), f64::from(offset[1]));
        Self {
            anchor,
            footprint,
            rect: [-width / 2.0 + dx, -height + dy, width / 2.0 + dx, dy],
        }
    }

    /// Ground art of `width` by `height` pixels on one tile, as the
    /// renderer draws flat isometric ground: at its own size, centred on
    /// the diamond, its bottom `(tile_height - 1) / 2` below the centre.
    /// Top-down ground covers its footprint whatever its size.
    pub fn ground(projection: Projection, footprint: [u16; 2], size: (u32, u32)) -> Self {
        let (width, height) = (f64::from(size.0), f64::from(size.1));
        let below = match projection {
            Projection::Isometric { tile_height, .. } => (f64::from(tile_height) - 1.0) / 2.0,
            Projection::TopDown { .. } => 0.0,
        };
        Self {
            anchor: Anchor::Ground,
            footprint,
            rect: [-width / 2.0, below - height, width / 2.0, below],
        }
    }
}

/// Whether `art` at head tile `tile`, raised by its tile height and `z`
/// by `raise` pixels, draws over the view `bounds` (`[x, y, width,
/// height]`): its footprint meets the bounds, or its art's rectangle
/// meets the area the bounds' tiles cover on screen at height 0. Art that
/// only touches that area's edge does not count. Ground art ignores
/// `raise`, as the renderer draws it on its tile.
pub(crate) fn reaches(
    projection: Projection,
    tile: [i64; 2],
    art: &Art,
    raise: f64,
    bounds: [i64; 4],
) -> bool {
    let [fw, fh] = art.footprint.map(i64::from);
    let footprint = [tile[0], tile[1], tile[0] + fw, tile[1] + fh];
    if meets(footprint, bounds) {
        return true;
    }
    let Some(origin) = origin(projection, art) else {
        return false;
    };
    // Relative to the head tile, so the arithmetic stays small.
    #[allow(clippy::cast_precision_loss)]
    let view = [
        (bounds[0] - tile[0]) as f64,
        (bounds[1] - tile[1]) as f64,
        (bounds[0] + bounds[2] - tile[0]) as f64,
        (bounds[1] + bounds[3] - tile[1]) as f64,
    ];
    if view.iter().any(|value| value.abs() > CLAMP_TILES) {
        return false;
    }
    let raise = if art.anchor == Anchor::Ground {
        0.0
    } else {
        raise
    };
    let [left, top, right, bottom] = art.rect;
    let (top, bottom) = (top - raise, bottom - raise);
    let open = |a: [f64; 2], b: [f64; 2]| a[0] < b[1] && b[0] < a[1];
    match projection {
        Projection::Isometric {
            tile_width,
            tile_height,
        } => {
            let a = f64::from(tile_width) / 2.0;
            let b = f64::from(tile_height) / 2.0;
            let screen = |u: f64, v: f64| [(u - v) * a, (u + v) * b];
            let anchor = screen(origin[0], origin[1]);
            let art = [
                anchor[0] + left,
                anchor[1] + top,
                anchor[0] + right,
                anchor[1] + bottom,
            ];
            let corners = [
                screen(view[0], view[1]),
                screen(view[2], view[1]),
                screen(view[2], view[3]),
                screen(view[0], view[3]),
            ];
            let span = |axis: usize| {
                corners
                    .iter()
                    .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], corner| {
                        [lo.min(corner[axis]), hi.max(corner[axis])]
                    })
            };
            // The art's rectangle on the lattice axes.
            let lattice =
                |sx: f64, sy: f64| [f64::midpoint(sx / a, sy / b), (sy / b - sx / a) / 2.0];
            let art_corners = [
                lattice(art[0], art[1]),
                lattice(art[2], art[1]),
                lattice(art[2], art[3]),
                lattice(art[0], art[3]),
            ];
            let art_span = |axis: usize| {
                art_corners
                    .iter()
                    .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], corner| {
                        [lo.min(corner[axis]), hi.max(corner[axis])]
                    })
            };
            // Two convex shapes meet exactly when they overlap along every
            // edge normal: the screen axes and the lattice axes.
            open([art[0], art[2]], span(0))
                && open([art[1], art[3]], span(1))
                && open(art_span(0), [view[0], view[2]])
                && open(art_span(1), [view[1], view[3]])
        }
        Projection::TopDown { tile_size } => {
            let size = f64::from(tile_size);
            let anchor = [origin[0] * size, origin[1] * size];
            open(
                [anchor[0] + left, anchor[0] + right],
                [view[0] * size, view[2] * size],
            ) && open(
                [anchor[1] + top, anchor[1] + bottom],
                [view[1] * size, view[3] * size],
            )
        }
    }
}

/// The lattice point `art` hangs from, relative to its head tile; `None`
/// for top-down ground, which covers its footprint exactly.
fn origin(projection: Projection, art: &Art) -> Option<[f64; 2]> {
    let [fw, fh] = art.footprint.map(f64::from);
    match (art.anchor, projection) {
        (Anchor::Ground, Projection::TopDown { .. }) => None,
        (Anchor::Ground, Projection::Isometric { .. }) => Some([0.5, 0.5]),
        (Anchor::Standing, Projection::Isometric { .. }) => Some([fw, fh]),
        (Anchor::Standing, Projection::TopDown { .. }) => Some([fw / 2.0, fh]),
    }
}

/// The tiles `art` at head tile `[0, 0]` can reach with no lift,
/// conservatively: `[x0, y0, x1, y1]`, the ends exclusive, the lattice
/// bounding box of its rectangle and its footprint.
fn extent(projection: Projection, art: &Art) -> [i64; 4] {
    let [fw, fh] = art.footprint.map(i64::from);
    let footprint = [0, 0, fw, fh];
    let Some(origin) = origin(projection, art) else {
        return footprint;
    };
    let [left, top, right, bottom] = art.rect;
    let (low, high) = match projection {
        Projection::Isometric {
            tile_width,
            tile_height,
        } => {
            // A screen offset (sx, sy) is the lattice offset
            // u = (sx / a + sy / b) / 2, v = (sy / b - sx / a) / 2.
            let a = f64::from(tile_width) / 2.0;
            let b = f64::from(tile_height) / 2.0;
            (
                [
                    f64::midpoint(left / a, top / b),
                    (top / b - right / a) / 2.0,
                ],
                [
                    f64::midpoint(right / a, bottom / b),
                    (bottom / b - left / a) / 2.0,
                ],
            )
        }
        Projection::TopDown { tile_size } => {
            let size = f64::from(tile_size);
            ([left / size, top / size], [right / size, bottom / size])
        }
    };
    let bound = CLAMP_TILES;
    #[allow(clippy::cast_possible_truncation)]
    let tile = |value: f64| {
        if value.is_finite() {
            value.clamp(-bound, bound) as i64
        } else {
            0
        }
    };
    [
        footprint[0].min(tile((origin[0] + low[0]).floor())),
        footprint[1].min(tile((origin[1] + low[1]).floor())),
        footprint[2].max(tile((origin[0] + high[0]).ceil())),
        footprint[3].max(tile((origin[1] + high[1]).ceil())),
    ]
}

/// Whether tiles `[x0, y0, x1, y1]` (ends exclusive) meet `bounds`
/// (`[x, y, width, height]`).
fn meets(tiles: [i64; 4], bounds: [i64; 4]) -> bool {
    tiles[0] < bounds[0] + bounds[2]
        && tiles[2] > bounds[0]
        && tiles[1] < bounds[1] + bounds[3]
        && tiles[3] > bounds[1]
}

/// How far beyond each side of a view the scan for objects must reach,
/// `[left, top, right, bottom]` in tiles, for objects of `arts` drawn with
/// no lift: the largest footprint and the tallest and widest art. Each
/// side is at most [`MAXIMUM_REACH_TILES`].
pub(crate) fn margin<'a>(projection: Projection, arts: impl Iterator<Item = &'a Art>) -> [i64; 4] {
    let mut margin = [0_i64; 4];
    for art in arts {
        // The head at the origin: a head x reaches the view when
        // x + x0 < right edge and x + x1 > left edge.
        let [x0, y0, x1, y1] = extent(projection, art);
        margin[0] = margin[0].max(x1 - 1);
        margin[1] = margin[1].max(y1 - 1);
        margin[2] = margin[2].max(-x0);
        margin[3] = margin[3].max(-y0);
    }
    margin.map(|side| side.clamp(0, MAXIMUM_REACH_TILES))
}

/// `bounds` grown by `margin` (see [`margin`]), saturating.
pub(crate) fn grown(bounds: [i64; 4], margin: [i64; 4]) -> [i64; 4] {
    let x = bounds[0].saturating_sub(margin[0]);
    let y = bounds[1].saturating_sub(margin[1]);
    let right = bounds[0]
        .saturating_add(bounds[2])
        .saturating_add(margin[2]);
    let bottom = bounds[1]
        .saturating_add(bounds[3])
        .saturating_add(margin[3]);
    [x, y, right.saturating_sub(x), bottom.saturating_sub(y)]
}

#[cfg(test)]
mod tests {
    use super::*;

    const ISO: Projection = Projection::Isometric {
        tile_width: 32,
        tile_height: 16,
    };
    const TOP: Projection = Projection::TopDown { tile_size: 32 };
    const VIEW: [i64; 4] = [0, 0, 3, 3];

    fn standing(size: (u32, u32)) -> Art {
        Art::new(Anchor::Standing, [1, 1], size, [0.0, 0.0], [1.0, 1.0])
    }

    #[test]
    fn tall_isometric_art_reaches_back_along_the_diagonal() {
        // Each diagonal step is 16 px up: art 32 px tall standing on (3, 3)
        // reaches into the view's far tile (2, 2); on (4, 4) its top only
        // touches the view's far corner.
        let art = standing((16, 32));
        assert!(reaches(ISO, [3, 3], &art, 0.0, VIEW));
        assert!(!reaches(ISO, [4, 4], &art, 0.0, VIEW));
        // Lift by height and z reaches further.
        assert!(reaches(ISO, [4, 4], &art, 8.0, VIEW));
        assert!(reaches(ISO, [5, 5], &art, 32.0, VIEW));
        assert!(!reaches(ISO, [5, 5], &art, 16.0, VIEW));
        // A short sprite beside the view's far corner does not reach in.
        assert!(!reaches(ISO, [3, 3], &standing((8, 8)), 0.0, VIEW));
        // Art on the view's own tiles always does.
        assert!(reaches(ISO, [2, 2], &standing((1, 1)), 0.0, VIEW));
    }

    #[test]
    fn top_down_art_reaches_up_rows_and_footprints_cover_their_tiles() {
        let art = standing((32, 96));
        assert!(reaches(TOP, [1, 4], &art, 0.0, VIEW));
        assert!(!reaches(TOP, [1, 5], &art, 0.0, VIEW));
        // Exactly one tile wide art beside the view only touches its edge.
        assert!(!reaches(TOP, [3, 1], &standing((32, 32)), 0.0, VIEW));
        let wide = Art::new(Anchor::Ground, [4, 4], (32, 32), [0.0, 0.0], [1.0, 1.0]);
        assert!(reaches(TOP, [-3, -3], &wide, 0.0, VIEW));
        assert!(!reaches(TOP, [-4, -4], &wide, 0.0, VIEW));
    }

    #[test]
    fn the_margin_covers_what_reaches_and_is_bounded() {
        let tall = standing((16, 160));
        let [left, top, right, bottom] = margin(ISO, [tall].iter());
        // Every head that reaches lies within the margin.
        for x in -40..40 {
            for y in -40..40 {
                if reaches(ISO, [x, y], &tall, 0.0, VIEW) {
                    assert!(x >= -left && y >= -top && x < 3 + right && y < 3 + bottom);
                }
            }
        }
        let huge = standing((8192, 8192));
        let huge_margin = margin(
            Projection::Isometric {
                tile_width: 2,
                tile_height: 2,
            },
            [huge].iter(),
        );
        assert!(huge_margin.iter().all(|side| *side == MAXIMUM_REACH_TILES));
        assert_eq!(grown([0, 0, 4, 4], [1, 2, 3, 4]), [-1, -2, 8, 10]);
    }
}
