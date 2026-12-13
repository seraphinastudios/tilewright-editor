// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Which tiles an object's art can reach, for culling a view by what it
//! draws rather than by head tiles (ADR 0021).
//!
//! This decides only which objects are handed to the shared renderer; it
//! never places, orders or picks anything. It follows the renderer's
//! documented anchors: standing art has its bottom centre at the front of
//! its footprint (the front corner in isometric projection, half a pixel
//! above it: exact at even zooms, where the renderer's `0.5 · zoom` lift
//! lands on whole pixels, and conservative to within a pixel otherwise,
//! where it snaps; the middle of the front edge top-down), moved by `offset_px`
//! and scaled about that point, and raised by its tile's height and `z`;
//! isometric ground art is centred on its diamond with its bottom
//! `(tile_height - 1) / 2` pixels below the centre, raised by its tile's
//! height; top-down ground covers its footprint. An object is drawn when
//! its footprint meets the view's tiles or its art's rectangle overlaps the
//! area those tiles cover on screen at some height between the lowest and
//! the highest of them. Art that only touches that area's edge is not
//! drawn: the renderer fills only the pixels whose centres lie inside a
//! quad, so such art covers no pixel of the view. Isometric ground's
//! rectangle is padded by one art pixel on each side, for bent ground,
//! which reaches about a pixel past its flat rectangle (the renderer maps
//! bent art onto a diamond enlarged by its seam bleed); ground is only
//! drawn on tiles of the view's height field.

use tilewright_render_world::{Anchor, Projection};

/// The most tiles beyond a view's bounds, on any side, that the chunk scan
/// reaches for objects whose art may reach in. Art reaching further from
/// its footprint than this is drawn when its head tile is within this
/// margin of the view, not beyond.
pub const MAXIMUM_REACH_TILES: i64 = 256;
/// Offsets in tiles are clamped to this, far beyond any reach counted, so
/// nothing overflows.
const CLAMP_TILES: f64 = 2048.0;
/// The art pixels an isometric ground rectangle is padded by on each side:
/// bent ground maps its art onto a diamond enlarged by the renderer's seam
/// bleed, so it reaches about a pixel past its flat rectangle.
const GROUND_PAD_PX: f64 = 1.0;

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

/// The view culling is against: its tile bounds `[x, y, width, height]`
/// and the lowest and highest rise of its tiles, in pixels.
#[derive(Clone, Copy, Debug)]
pub(crate) struct View {
    pub bounds: [i64; 4],
    pub rise: [f64; 2],
}

/// Whether `art` at head tile `tile`, raised by `raise` pixels (its tile's
/// height and, for standing art, its `z`), draws over `view`: its
/// footprint meets the view's bounds, or its rectangle (padded, for
/// ground) meets the
/// area the bounds' tiles cover on screen at some height of the view's.
/// Art that only touches that area's edge does not count.
pub(crate) fn reaches(
    projection: Projection,
    tile: [i64; 2],
    art: &Art,
    raise: f64,
    view: View,
) -> bool {
    let bounds = view.bounds;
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
    let tiles = [
        (bounds[0] - tile[0]) as f64,
        (bounds[1] - tile[1]) as f64,
        (bounds[0] + bounds[2] - tile[0]) as f64,
        (bounds[1] + bounds[3] - tile[1]) as f64,
    ];
    if tiles.iter().any(|value| value.abs() > CLAMP_TILES) {
        return false;
    }
    // Standing on the isometric front corner, the renderer lifts the foot
    // `0.5 · zoom` screen pixels, half an art pixel: exact at even zooms,
    // snapped to within a pixel at others.
    let foot = match (art.anchor, projection) {
        (Anchor::Standing, Projection::Isometric { .. }) => 0.5,
        _ => 0.0,
    };
    // The view's tiles risen by `h` meet the art exactly where the view at
    // height 0 meets the art lowered by `h`: lowered by every rise of the
    // view's, the rectangle sweeps down from its lowest to its highest.
    let [left, top, right, bottom] = art.rect;
    let lower = |y: f64, by: f64| y - raise - foot + by;
    let pad = pad(art);
    let (left, right) = (left - pad, right + pad);
    let (top, bottom) = (
        lower(top, view.rise[0]) - pad,
        lower(bottom, view.rise[1]) + pad,
    );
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
                screen(tiles[0], tiles[1]),
                screen(tiles[2], tiles[1]),
                screen(tiles[2], tiles[3]),
                screen(tiles[0], tiles[3]),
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
            // Two convex shapes meet when they overlap along every edge
            // normal: the screen axes and the lattice axes.
            open([art[0], art[2]], span(0))
                && open([art[1], art[3]], span(1))
                && open(art_span(0), [tiles[0], tiles[2]])
                && open(art_span(1), [tiles[1], tiles[3]])
        }
        Projection::TopDown { tile_size } => {
            let size = f64::from(tile_size);
            let anchor = [origin[0] * size, origin[1] * size];
            open(
                [anchor[0] + left, anchor[0] + right],
                [tiles[0] * size, tiles[2] * size],
            ) && open(
                [anchor[1] + top, anchor[1] + bottom],
                [tiles[1] * size, tiles[3] * size],
            )
        }
    }
}

/// The pixels `art`'s rectangle is padded by on each side.
fn pad(art: &Art) -> f64 {
    if art.anchor == Anchor::Ground {
        GROUND_PAD_PX
    } else {
        0.0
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
    let (left, top, right, bottom) = (
        left - pad(art),
        top - pad(art) - 0.5,
        right + pad(art),
        bottom + pad(art),
    );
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
/// `[left, top, right, bottom]` in tiles, for objects of `arts`: the
/// largest footprint and the tallest and widest art, as
/// [`reaches`] pads it, and `lift` pixels further on every side for art
/// raised or lowered against the view by heights and `z`. Each side is at
/// most [`MAXIMUM_REACH_TILES`].
pub(crate) fn margin<'a>(
    projection: Projection,
    arts: impl Iterator<Item = &'a Art>,
    lift: f64,
) -> [i64; 4] {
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
    // A lift of one tile's height (isometric: one diagonal step, which is
    // one tile along both axes) moves art one tile.
    let step = match projection {
        Projection::Isometric { tile_height, .. } => f64::from(tile_height),
        Projection::TopDown { tile_size } => f64::from(tile_size),
    };
    #[allow(clippy::cast_possible_truncation)]
    let lifted = if lift.is_finite() {
        (lift.abs() / step).ceil().min(CLAMP_TILES) as i64
    } else {
        MAXIMUM_REACH_TILES
    };
    margin.map(|side| side.saturating_add(lifted).clamp(0, MAXIMUM_REACH_TILES))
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
    const VIEW: View = View {
        bounds: [0, 0, 3, 3],
        rise: [0.0, 0.0],
    };

    fn standing(size: (u32, u32)) -> Art {
        Art::new(Anchor::Standing, [1, 1], size, [0.0, 0.0], [1.0, 1.0])
    }

    // Isometric, a diagonal step is 16 px; the view's far corner, the
    // front corner of (2, 2), is at y = 48 from the top corner of (0, 0).

    #[test]
    fn tall_isometric_art_reaches_back_along_the_diagonal() {
        // 32 px art on (3, 3) stands at y = 64 and reaches up to 31.5. On
        // (4, 4) its top is at 80 - 32 lifted by the modelled half-pixel
        // foot, 47.5, half a pixel inside the far corner's 48, so it counts;
        // the renderer, snapping, may draw it on that corner exactly.
        let art = standing((16, 32));
        assert!(reaches(ISO, [3, 3], &art, 0.0, VIEW));
        assert!(reaches(ISO, [4, 4], &art, 0.0, VIEW));
        assert!(!reaches(ISO, [5, 5], &art, 0.0, VIEW));
        // Lift by height and z reaches further.
        assert!(reaches(ISO, [5, 5], &art, 16.0, VIEW));
        assert!(!reaches(ISO, [5, 5], &art, 15.0, VIEW));
        // A short sprite beside the view's far corner does not reach in.
        assert!(!reaches(ISO, [3, 3], &standing((8, 8)), 0.0, VIEW));
        // Art on the view's own tiles always does.
        assert!(reaches(ISO, [2, 2], &standing((1, 1)), 0.0, VIEW));
    }

    #[test]
    fn art_that_only_touches_the_view_s_edge_is_not_drawn() {
        // Top-down, art exactly a tile tall on the row below the view, or a
        // tile wide beside it, touches the view's edge: the renderer fills
        // no pixel of the view with it.
        assert!(!reaches(TOP, [1, 3], &standing((32, 32)), 0.0, VIEW));
        assert!(!reaches(TOP, [3, 1], &standing((32, 32)), 0.0, VIEW));
        // A pixel more does reach.
        assert!(reaches(TOP, [1, 3], &standing((32, 33)), 0.0, VIEW));
        assert!(reaches(TOP, [3, 1], &standing((34, 32)), 0.0, VIEW));
    }

    #[test]
    fn offset_and_scale_move_the_art_that_reaches() {
        let plain = standing((16, 16));
        assert!(!reaches(ISO, [6, 6], &plain, 0.0, VIEW));
        let raised = Art::new(Anchor::Standing, [1, 1], (16, 16), [0.0, -80.0], [1.0, 1.0]);
        assert!(reaches(ISO, [6, 6], &raised, 0.0, VIEW));
        assert!(!reaches(ISO, [5, 5], &plain, 0.0, VIEW));
        let big = Art::new(Anchor::Standing, [1, 1], (16, 16), [0.0, 0.0], [6.0, 6.0]);
        assert!(reaches(ISO, [5, 5], &big, 0.0, VIEW));
    }

    #[test]
    fn an_isometric_footprint_moves_the_foot_to_its_front_corner() {
        // A 3 x 1 footprint on (-3, 0) stands on the view's left edge.
        let wide = Art::new(Anchor::Standing, [3, 1], (32, 32), [0.0, 0.0], [1.0, 1.0]);
        assert!(reaches(ISO, [-3, 0], &wide, 0.0, VIEW));
        assert!(!reaches(ISO, [-3, 0], &standing((32, 32)), 0.0, VIEW));
    }

    #[test]
    fn the_view_s_own_heights_count() {
        let art = standing((16, 16));
        assert!(!reaches(ISO, [4, 4], &art, 0.0, VIEW));
        let sunk = View {
            rise: [-40.0, -40.0],
            ..VIEW
        };
        assert!(reaches(ISO, [4, 4], &art, 0.0, sunk));
        // Partly sunk: the art meets the view's lowest tiles.
        let partly = View {
            rise: [-40.0, 0.0],
            ..VIEW
        };
        assert!(reaches(ISO, [4, 4], &art, 0.0, partly));
        let raised = View {
            rise: [0.0, 40.0],
            ..VIEW
        };
        // Raised view tiles move away from art in front of them.
        assert!(!reaches(ISO, [4, 4], &art, 0.0, raised));
    }

    #[test]
    fn isometric_ground_hangs_below_its_centre_and_rises_with_its_tile() {
        // Wide, flat ground art on (-1, 0) reaches into the view only with
        // its bottom, which is 7.5 px below its diamond's centre.
        let view = View {
            bounds: [0, 0, 2, 2],
            rise: [0.0, 0.0],
        };
        let flat = Art::ground(ISO, [1, 1], (96, 4));
        assert!(reaches(ISO, [-1, 0], &flat, 0.0, view));
        // Tall ground in front of the view reaches in when its tile is high.
        let tile = Art::ground(ISO, [1, 1], (32, 16));
        assert!(!reaches(ISO, [4, 4], &tile, 0.0, VIEW));
        assert!(reaches(ISO, [4, 4], &tile, 40.0, VIEW));
    }

    #[test]
    fn isometric_ground_on_a_corner_ring_tile_is_padded_for_bent_edges() {
        // 32 x 15 ground art on (3, 3), the ring tile beyond the view's far
        // corner (y = 48), is centred at y = 56 with its bottom 7.5 below:
        // its top is at 48.5, half a pixel short of the corner. Bent, it
        // can reach about a pixel further, so it counts.
        let tile = Art::ground(ISO, [1, 1], (32, 15));
        assert!(reaches(ISO, [3, 3], &tile, 0.0, VIEW));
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
    fn top_down_standing_art_is_centred_on_its_footprint() {
        // A 4 x 1 footprint on (-4, 1), just left of the view, is centred
        // on x = -2 tiles: 160 px art reaches 16 px into the view; on
        // (-6, 1) it does not.
        let art = Art::new(Anchor::Standing, [4, 1], (160, 32), [0.0, 0.0], [1.0, 1.0]);
        assert!(reaches(TOP, [-4, 1], &art, 0.0, VIEW));
        assert!(!reaches(TOP, [-6, 1], &art, 0.0, VIEW));
    }

    #[test]
    fn the_margin_covers_what_reaches_and_is_bounded() {
        let tall = standing((16, 160));
        for lift in [0.0, 70.0] {
            let [left, top, right, bottom] = margin(ISO, [tall].iter(), lift);
            // Every head that reaches lies within the margin.
            for x in -40..40 {
                for y in -40..40 {
                    for raise in [-lift, lift] {
                        if reaches(ISO, [x, y], &tall, raise, VIEW) {
                            assert!(
                                x >= -left && y >= -top && x < 3 + right && y < 3 + bottom,
                                "{x} {y} {raise}"
                            );
                        }
                    }
                }
            }
        }
        let still = margin(ISO, [tall].iter(), 0.0);
        // 70 px of lift is 4.375 diagonal steps: five tiles more.
        let lifted = margin(ISO, [tall].iter(), 70.0);
        assert_eq!(lifted, still.map(|side| side + 5));
        let huge = standing((8192, 8192));
        let huge_margin = margin(
            Projection::Isometric {
                tile_width: 2,
                tile_height: 2,
            },
            [huge].iter(),
            0.0,
        );
        assert!(huge_margin.iter().all(|side| *side == MAXIMUM_REACH_TILES));
        assert_eq!(grown([0, 0, 4, 4], [1, 2, 3, 4]), [-1, -2, 8, 10]);
    }
}
