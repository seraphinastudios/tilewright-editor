// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Scene assembly only. Typography, clipping and quad generation belong to the
//! shared renderer. Palette thumbnails are whole, unclipped, unpickable quads
//! that sample ready World textures; rows that are not wholly visible get
//! none. A running brush stroke's live preview is unpickable copies of the
//! prepared exact cell quads, placed in the World's own draw order. The
//! World scene and
//! its exact picking masks remain untouched.
use crate::workspace_ui::{Rect, Widget, WorkspaceUi};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
};
use tilewright_editor_preview::{PreparedPreview, SelectionKey};
use tilewright_editor_ui::text_input::{TextInputSnapshot, TextRevision};
use tilewright_render_resources::{
    Error as ResourceError, ResourceBlob, ResourceProvider, ResourceRequest,
};
use tilewright_render_ui::{
    TextAffinity, TextCursor, TextSystem, UiDisplayList, UiLimits, UiPaint, UiPrimitive, UiRect,
    UiTexture, UiViewport, UnicodeLayout, UnicodeTexture, builtin,
};
use tilewright_scene::{
    Digest256, Layer, Quad, ResourceId, Sampling, SceneBundle, SceneLimits, SemanticId,
};

type Result<T> = std::result::Result<T, CompositionError>;

#[derive(Debug)]
pub enum CompositionError {
    TargetMismatch,
    SemanticIdentityExhausted,
    ResourceIdentityExhausted,
    PainterOrderExhausted,
    Text(tilewright_render_ui::TextError),
    Scene(tilewright_scene::Error),
}
impl fmt::Display for CompositionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(error) => fmt::Display::fmt(error, formatter),
            Self::Scene(error) => fmt::Display::fmt(error, formatter),
            other => write!(formatter, "UI composition refused: {other:?}"),
        }
    }
}
impl std::error::Error for CompositionError {}

#[derive(Clone, Debug)]
pub struct EditableGeometry {
    pub revision: TextRevision,
    pub layout: UnicodeLayout,
    pub origin: [f32; 2],
    pub clip: UiRect,
    pub snapshot: TextInputSnapshot,
    /// The shared field's own geometry.
    pub shared: crate::shared_field::SharedGeometry,
}
pub struct Presentation {
    pub scene: SceneBundle,
    pub resources: Arc<dyn ResourceProvider>,
    pub unsupported_runs: usize,
    pub editable: Option<EditableGeometry>,
}
struct Resources {
    world: Arc<dyn ResourceProvider>,
    textures: Vec<UnicodeTexture>,
    solid: UiTexture,
}
impl ResourceProvider for Resources {
    fn load(&self, request: ResourceRequest) -> std::result::Result<ResourceBlob, ResourceError> {
        request.validate()?;
        let expected = self
            .textures
            .iter()
            .find(|texture| texture.identity.id == request.id)
            .map(|texture| (texture.identity, texture.bytes.as_ref()))
            .or_else(|| {
                (request.id == self.solid.id).then_some((self.solid, builtin::SOLID_BYTES))
            });
        if let Some((identity, bytes)) = expected {
            if request.revision != identity.revision || request.digest != identity.digest {
                return Err(ResourceError::DigestMismatch);
            }
            if bytes.len() > request.maximum_bytes {
                return Err(ResourceError::LimitExceeded);
            }
            return ResourceBlob::for_request(request, bytes.to_vec());
        }
        self.world.load(request)
    }
}
/// Logical inset of a row thumbnail's square box from the row's top-left.
pub const THUMBNAIL_INSET: u32 = 2;
/// Most thumbnails one frame draws. Only visible rows carry one, and the
/// sidebar shows far fewer rows than this at any supported size.
pub const MAX_THUMBNAILS: usize = 64;

/// Logical text indent of a row that starts with a thumbnail: the square
/// box plus a gap.
pub const fn thumbnail_indent(row_height: u32) -> u32 {
    row_height
}

/// Physical pixel rectangle of the thumbnail of an image of `size` texels
/// in the logical `row`: a square box inset at the row's start, the image
/// scaled to fit it with its aspect ratio kept, centred, and snapped to
/// whole physical pixels. `None` unless the row lies wholly inside the
/// logical `clip` (the sidebar). Rows are whole, so a thumbnail is drawn
/// whole or not at all; it never needs partial clipping and can never
/// reach the toolbar, the status panel or the World view.
pub fn thumbnail_rect(ui: &WorkspaceUi, row: Rect, clip: Rect, size: (u32, u32)) -> Option<Rect> {
    let end = |start: u32, length: u32| u64::from(start) + u64::from(length);
    if row.x < clip.x
        || row.y < clip.y
        || end(row.x, row.width) > end(clip.x, clip.width)
        || end(row.y, row.height) > end(clip.y, clip.height)
        || size.0 == 0
        || size.1 == 0
    {
        return None;
    }
    let square = row.height.checked_sub(2 * THUMBNAIL_INSET)?;
    if square == 0 || row.width < thumbnail_indent(row.height) {
        return None;
    }
    let boxed = ui.scale(Rect {
        x: row.x + THUMBNAIL_INSET,
        y: row.y + THUMBNAIL_INSET,
        width: square,
        height: square,
    });
    if boxed.width == 0 || boxed.height == 0 {
        return None;
    }
    let (width, height) = (u64::from(size.0), u64::from(size.1));
    let (box_width, box_height) = (u64::from(boxed.width), u64::from(boxed.height));
    // Round to nearest; the limiting side fills the box exactly.
    let (fitted_width, fitted_height) = if width * box_height <= height * box_width {
        ((width * box_height * 2 + height) / (height * 2), box_height)
    } else {
        (box_width, (height * box_width * 2 + width) / (width * 2))
    };
    let fitted_width = u32::try_from(fitted_width.clamp(1, box_width)).ok()?;
    let fitted_height = u32::try_from(fitted_height.clamp(1, box_height)).ok()?;
    Some(Rect {
        x: boxed.x + (boxed.width - fitted_width) / 2,
        y: boxed.y + (boxed.height - fitted_height) / 2,
        width: fitted_width,
        height: fitted_height,
    })
}

/// One textured, unpickable interface quad per visible thumbnail row, at
/// most [`MAX_THUMBNAILS`]. Each samples the prototype's whole ready
/// texture, the same identity the World scene uses. Semantic identities
/// start after `identity`; painter order matches the row's text, above the
/// row's background.
#[allow(clippy::cast_precision_loss)]
fn thumbnail_quads(ui: &WorkspaceUi, identity: u32) -> Result<Vec<Quad>> {
    let mut quads = Vec::new();
    let mut next = identity;
    for (index, widget) in ui.widgets.iter().enumerate() {
        let Some(texture) = widget.thumbnail else {
            continue;
        };
        if quads.len() == MAX_THUMBNAILS {
            break;
        }
        let Some(target) = thumbnail_rect(
            ui,
            widget.layout,
            ui.logical_sidebar,
            (texture.width, texture.height),
        ) else {
            continue;
        };
        let order = u32::try_from(index)
            .ok()
            .and_then(|index| index.checked_mul(2))
            .and_then(|index| index.checked_add(2))
            .ok_or(CompositionError::PainterOrderExhausted)?;
        next = next
            .checked_add(1)
            .ok_or(CompositionError::SemanticIdentityExhausted)?;
        let (left, top) = (target.x as f32, target.y as f32);
        let right = (target.x + target.width) as f32;
        let bottom = (target.y + target.height) as f32;
        quads.push(Quad {
            semantic_id: SemanticId(next),
            part: 0,
            resource_id: texture.id,
            resource_revision: texture.revision,
            resource_digest: texture.digest,
            frame: None,
            positions: [[left, top], [right, top], [right, bottom], [left, bottom]],
            uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            depth: 0,
            painter_order: order,
            color: if widget.enabled {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                [1.0, 1.0, 1.0, 0.5]
            },
            grayscale: if widget.enabled { 0.0 } else { 1.0 },
            glow: None,
            pickable: false,
            sampling: Sampling::Linear,
            layer: Layer::Interface,
        });
    }
    Ok(quads)
}

/// Tint of the live brush-stroke preview: neutral white at 45 % opacity,
/// multiplied with the opaque cell reference art, so each marked cell is
/// lightened evenly whatever its terrain. It has little contrast on very
/// light terrain.
pub const STROKE_PREVIEW_TINT: [f32; 4] = [1.0, 1.0, 1.0, 0.45];

/// The live brush-stroke preview: a copy of every quad of the prepared
/// exact cell scene whose cell is in `cells`, tinted with
/// [`STROKE_PREVIEW_TINT`] and unpickable. The cell scene is what the exact
/// cell mask is rasterised from, compiled by the shared renderer with the
/// same camera and height field as the terrain, so the copies have each
/// cell's projected shape, including height-bent and stretched tiles split
/// into several quads. Nothing is projected here.
///
/// The copies are World-layer quads placed in the prepared World scene's
/// own draw order. `PreparedPreview::cell_slots`, computed on first use per
/// prepared scene by compiling the World's terrain, the cell reference
/// objects and the World's placed objects together with the shared
/// renderer, gives each cell the `(depth, painter order)` of the last World
/// quad drawn before it; composition gives the copy a semantic identity
/// above every World quad, so it draws directly after that quad and before
/// anything the World draws later: objects on the tile (including objects
/// on the grid's own ground render layer), nearer tiles and higher ground
/// layers cover it as they cover the terrain. Cells without terrain get
/// their own position in the order, not an earlier cell's. A cell drawn
/// before every World quad draws first. When the slots are unavailable
/// (the combined scene could not be compiled) there are no copies at all;
/// callers say so. The copies are a subset of a scene that already met the
/// scene limits; semantic identities are assigned when composed. Copies of
/// two overlays in one slot draw in the order the overlays are passed to
/// [`compose_with_overlay`].
pub fn stroke_overlay(prepared: &PreparedPreview, cells: &BTreeSet<SelectionKey>) -> Vec<Quad> {
    world_ordered_copies(prepared, |key| {
        cells.contains(key).then_some(STROKE_PREVIEW_TINT)
    })
}

/// The mark of a cell a running sculpt stroke would change: a magenta
/// copy of the cell's flat shape at half its size about its centre, ringed
/// first in [`SCULPT_MARK_LIGHT`] and then in [`SCULPT_MARK_DARK`], so the
/// cell's own height band still shows around it and the ring differs from
/// every band in lightness, not only in hue (tested). No height band
/// (violet through teal and green to pale yellow, filling the whole tile),
/// no zone tint (translucent, the whole tile) or badge (in a corner)
/// looks like it.
pub const SCULPT_MARK: [f32; 4] = [0.93, 0.16, 0.62, 1.0];
/// The ring's inner, light line and its outer, dark one.
pub const SCULPT_MARK_LIGHT: [f32; 4] = BADGE_LIGHT;
pub const SCULPT_MARK_DARK: [f32; 4] = BADGE_DARK;
/// A sculpt mark is its cell's bounds scaled by this much about their
/// centre.
pub const SCULPT_MARK_SCALE: f32 = 0.5;
/// Width of each line of the ring, in scene pixels, at most: a line is
/// never wider than a quarter of the mark's nearest-edge distance, so the
/// ring stays inside its own tile at any zoom ([`sculpt_ring`]).
pub const SCULPT_RING: f32 = 1.5;
/// A mark whose smaller half-extent is below this many scene pixels gets no
/// ring: at the smallest zooms the magenta mark alone shows.
pub const SCULPT_RING_SMALLEST_MARK: f32 = 3.0;

/// The width of each ring line of a mark with half-extents `a` and `b` in
/// the shape `shape`: [`SCULPT_RING`], or a quarter of the mark's
/// nearest-edge distance when that is less; `None` (no ring) for a mark
/// smaller than [`SCULPT_RING_SMALLEST_MARK`].
#[must_use]
pub fn sculpt_ring(a: f32, b: f32, shape: CellShape) -> Option<f32> {
    if a.min(b) < SCULPT_RING_SMALLEST_MARK {
        return None;
    }
    Some(SCULPT_RING.min(nearest_edge(a, b, shape) / 4.0))
}

/// The distance from the centre of a shape with half-extents `a` and `b`
/// to its nearest edge, measured perpendicular to the edge.
fn nearest_edge(a: f32, b: f32, shape: CellShape) -> f32 {
    match shape {
        CellShape::Square => a.min(b),
        CellShape::Diamond => a * b / a.hypot(b),
    }
}

/// The live preview of a sculpt stroke: on every tile of `cells`, three
/// flat quads made from the union bounds of the tile's exact cell quads
/// (however many parts bent ground splits it into): the dark ring, the
/// light ring, then the [`SCULPT_MARK`]. Each is the tile's cell art on
/// those bounds scaled by [`SCULPT_MARK_SCALE`] about their centre, the
/// rings grown by twice and once the line width [`sculpt_ring`] gives, so
/// each ring line shows that wide and the ring stays inside the tile; a
/// mark too small for a ring is drawn alone. They take the badges' place
/// after the last World quad, above every tile and object, so no object,
/// nearer tile or later part of the same tile covers the ring; they draw in
/// that order, the mark last (pass them before the badges to keep badges
/// on top). Unpickable; they need no cell slots.
pub fn sculpt_overlay(
    prepared: &PreparedPreview,
    cells: &BTreeSet<[i64; 2]>,
    shape: CellShape,
) -> Vec<Quad> {
    ringed_marks(prepared, cells, shape, SCULPT_MARK, SCULPT_MARK_SCALE)
}

/// The mark of a tile an area erase would remove objects from: red, where
/// a sculpt mark is magenta and a road point amber, ringed and placed like
/// a sculpt mark ([`sculpt_overlay`]), above every tile and object, so the
/// objects that go never hide it. Area erases run only in Place mode, where
/// no sculpt mark, road point or terrain edit mark shows.
pub const REMOVAL_MARK: [f32; 4] = [0.9, 0.08, 0.08, 1.0];

/// The marks of the tiles in `cells` that a running area erase would
/// remove objects from ([`REMOVAL_MARK`]). Unpickable; they need no cell
/// slots.
pub fn removal_marks(
    prepared: &PreparedPreview,
    cells: &BTreeSet<[i64; 2]>,
    shape: CellShape,
) -> Vec<Quad> {
    ringed_marks(prepared, cells, shape, REMOVAL_MARK, SCULPT_MARK_SCALE)
}

/// The mark of a point of the road being drawn: amber, where a sculpt
/// mark is magenta; ringed and placed like one ([`sculpt_overlay`]).
/// Sculpt marks show only in Sculpt mode and road points only in Terrain
/// mode, so the two never show together.
pub const ROAD_POINT_MARK: [f32; 4] = [1.0, 0.62, 0.05, 1.0];

/// The points of the road being drawn: on every tile of `points` the ringed
/// centre mark of [`sculpt_overlay`] in [`ROAD_POINT_MARK`], above every
/// tile and object. Unpickable; they need no cell slots.
pub fn road_point_overlay(
    prepared: &PreparedPreview,
    points: &BTreeSet<[i64; 2]>,
    shape: CellShape,
) -> Vec<Quad> {
    ringed_marks(prepared, points, shape, ROAD_POINT_MARK, SCULPT_MARK_SCALE)
}

/// The mark of a tile where a styled road would place a wall piece:
/// green; and of an existing piece of the style it would turn to join the
/// new wall: blue. Both are ringed like a sculpt mark and smaller, at
/// [`WALL_MARK_SCALE`] of the tile, so on a road point's tile (amber) or a
/// tile whose height the road changes (magenta) the wall mark sits inside
/// that one's.
pub const WALL_PIECE_MARK: [f32; 4] = [0.15, 0.78, 0.3, 1.0];
pub const WALL_TURN_MARK: [f32; 4] = [0.25, 0.4, 1.0, 1.0];
pub const WALL_MARK_SCALE: f32 = 0.26;

/// The marks of a styled road's wall: on every tile of `pieces` the
/// ringed [`WALL_PIECE_MARK`], on every tile of `turned` the ringed
/// [`WALL_TURN_MARK`], above every tile and object like
/// [`sculpt_overlay`]'s. Unpickable; they need no cell slots.
pub fn wall_marks(
    prepared: &PreparedPreview,
    pieces: &BTreeSet<[i64; 2]>,
    turned: &BTreeSet<[i64; 2]>,
    shape: CellShape,
) -> Vec<Quad> {
    let mut marks = ringed_marks(prepared, pieces, shape, WALL_PIECE_MARK, WALL_MARK_SCALE);
    marks.extend(ringed_marks(
        prepared,
        turned,
        shape,
        WALL_TURN_MARK,
        WALL_MARK_SCALE,
    ));
    marks
}

/// The preview of the object a click in Place mode would put down, in its
/// own art.
pub const PLACE_GHOST_TINT: [f32; 4] = [1.0, 1.0, 1.0, 0.7];
/// The ghost of a derived tile a terrain edit would draw: the tile's own
/// art at 70 % opacity, so the tile it replaces still shows through.
pub const TRANSITION_GHOST_TINT: [f32; 4] = [1.0, 1.0, 1.0, 0.7];
/// A derived tile a terrain edit would take away: a copy of the tile
/// tinted red at 75 % over itself (on dark edge art it reads brown).
pub const TRANSITION_REMOVED_TINT: [f32; 4] = [1.0, 0.25, 0.2, 0.75];
/// The mark of a tile whose derived tiles a terrain edit changes: cyan,
/// where a sculpt mark is magenta and a road point amber; and of a hand
/// override in the edit's area that the rules would not draw: red. Both
/// are ringed like a sculpt mark, smaller: the change mark at
/// [`TRANSITION_MARK_SCALE`] and the override mark at
/// [`OVERRIDE_MARK_SCALE`] of the tile, so on one tile the change mark
/// sits inside the override's.
pub const TRANSITION_MARK: [f32; 4] = [0.1, 0.82, 0.95, 1.0];
pub const OVERRIDE_MARK: [f32; 4] = [0.95, 0.2, 0.12, 1.0];
pub const TRANSITION_MARK_SCALE: f32 = 0.22;
pub const OVERRIDE_MARK_SCALE: f32 = 0.38;

/// The marks of a terrain edit's result preview: on every tile of
/// `overrides` the ringed [`OVERRIDE_MARK`], then on every tile of
/// `changed` the ringed [`TRANSITION_MARK`], above every tile and object
/// like [`sculpt_overlay`]'s. Unpickable; they need no cell slots.
pub fn transition_marks(
    prepared: &PreparedPreview,
    changed: &BTreeSet<[i64; 2]>,
    overrides: &BTreeSet<[i64; 2]>,
    shape: CellShape,
) -> Vec<Quad> {
    let mut marks = ringed_marks(
        prepared,
        overrides,
        shape,
        OVERRIDE_MARK,
        OVERRIDE_MARK_SCALE,
    );
    marks.extend(ringed_marks(
        prepared,
        changed,
        shape,
        TRANSITION_MARK,
        TRANSITION_MARK_SCALE,
    ));
    marks
}

/// The slope and fall marks of the height tint: a strip along a tile's side
/// in this tone where a move across it is a fall (the tile is the higher
/// one), and in [`BLOCKED_MARK`] where it is blocked (the lower one). An
/// edge is either a step both ways, unmarked, or a fall one way and blocked
/// the other, so each marked edge shows a light strip on its high tile and
/// a dark one on its low tile, each along its own tile's drawn edge. Where
/// the two tiles are drawn apart (a top-down tile shifts up by its height,
/// and bent isometric tiles part at a cliff) the two strips do too. The
/// tones are the badges' own.
pub const FALL_MARK: [f32; 4] = BADGE_LIGHT;
pub const BLOCKED_MARK: [f32; 4] = BADGE_DARK;
/// Width of a slope or fall strip in scene pixels, at most: never more
/// than a quarter of the distance from the tile's drawn centre to the side,
/// so the strips of opposite sides never meet.
pub const MOVEMENT_MARK_WIDTH: f32 = 2.0;

/// The drawn outline of a tile, in scene pixels: its four corners,
/// clockwise, starting with the corner where its `x - 1` and `y - 1` sides
/// meet (so corners 0 to 1 are the `y - 1` side, 1 to 2 `x + 1`, 2 to 3
/// `y + 1` and 3 to 0 `x - 1`), and its centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileOutline {
    pub corners: [[f32; 2]; 4],
    pub centre: [f32; 2],
}

/// The points of the cell reference art that are its drawn shape's
/// corners, clockwise, then its centre, in texture coordinates: the
/// square's corners top-down, the inscribed diamond's (the midpoints of the
/// art's sides) isometric. The first side, corner 0 to corner 1, is the
/// tile's `y - 1` side; then `x + 1`, `y + 1` and `x - 1`.
fn outline_points(shape: CellShape) -> [[f32; 2]; 5] {
    match shape {
        CellShape::Square => [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [0.5, 0.5]],
        CellShape::Diamond => [[0.5, 0.0], [1.0, 0.5], [0.5, 1.0], [0.0, 0.5], [0.5, 0.5]],
    }
}

/// Where the renderer draws art point `uv` (texture coordinates) of a
/// tile whose cell art it drew as `parts`: in the part whose texture
/// rectangle holds the point (the nearest one, extended, when none does,
/// as at a fractional zoom's inset texture edges), interpolated between
/// the part's corners. A flat tile is one quad, so this is exact; a bent
/// isometric tile is the renderer's 4 × 4 mesh, whose vertices lie on
/// every quarter of the art, so its corners and centre are mesh vertices
/// and also exact.
fn drawn_point(parts: &[&Quad], uv: [f32; 2]) -> Option<[f32; 2]> {
    let outside = |quad: &Quad| {
        let range = |axis: usize| {
            let values = quad.uvs.map(|point| point[axis]);
            let low = values.iter().copied().fold(f32::INFINITY, f32::min);
            let high = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            (low - uv[axis]).max(uv[axis] - high).max(0.0)
        };
        range(0) + range(1)
    };
    let quad = parts
        .iter()
        .min_by(|a, b| outside(a).total_cmp(&outside(b)))?;
    // Corners in the order top left, top right, bottom right, bottom left,
    // in the texture as on screen.
    let [[u0, v0], [u1, _], [_, v1], _] = quad.uvs;
    let fraction = |value: f32, start: f32, end: f32| {
        if (end - start).abs() <= f32::EPSILON {
            0.5
        } else {
            (value - start) / (end - start)
        }
    };
    let (across, down) = (fraction(uv[0], u0, u1), fraction(uv[1], v0, v1));
    let [top_left, top_right, bottom_right, bottom_left] = quad.positions;
    let blend = |axis: usize| {
        (1.0 - across) * (1.0 - down) * top_left[axis]
            + across * (1.0 - down) * top_right[axis]
            + across * down * bottom_right[axis]
            + (1.0 - across) * down * bottom_left[axis]
    };
    Some([blend(0), blend(1)])
}

/// The drawn outline of a tile whose cell art the renderer drew as
/// `parts`, in `shape`: [`outline_points`] mapped by [`drawn_point`].
pub fn tile_outline(parts: &[&Quad], shape: CellShape) -> Option<TileOutline> {
    let [a, b, c, d, centre] = outline_points(shape).map(|uv| drawn_point(parts, uv));
    Some(TileOutline {
        corners: [a?, b?, c?, d?],
        centre: centre?,
    })
}

/// The slope and fall marks ([`FALL_MARK`], [`BLOCKED_MARK`]) of every
/// drawn tile of `marks` (by plane tile; each side as
/// [`tilewright_editor_ui::movement::judged_sides`] judges it): for each
/// side that is a fall or blocked, a strip inside the tile along that side
/// of the tile as drawn ([`tile_outline`]): on a bent isometric tile, along
/// its bent edge. The side toward plane `x + 1` is a top-down tile's right
/// edge and an isometric tile's lower right edge (`y + 1`: bottom, lower
/// left). In a view turned `turns` quarter turns (ADR 0022) each plane
/// side is the drawn edge that many places further clockwise. They take the badges' place after the last World quad, above
/// every tile and object; pass them before the sculpt marks and badges,
/// which then draw over them. A tile the view does not draw gets none.
/// Unpickable; they need no cell slots.
pub fn movement_overlay(
    prepared: &PreparedPreview,
    marks: &BTreeMap<[i64; 2], tilewright_editor_ui::movement::Sides>,
    shape: CellShape,
    turns: u8,
) -> Vec<Quad> {
    use tilewright_editor_ui::movement::Side;
    use tilewright_source::Move;
    if marks.is_empty() {
        return Vec::new();
    }
    let (depth, painter_order) = above_world(prepared);
    let mut tiles: BTreeMap<[i64; 2], Vec<&Quad>> = BTreeMap::new();
    for quad in prepared.cell_scene.quads() {
        if let Some(SelectionKey::Cell { x, y, .. }) = prepared.cell_picks.get(&quad.semantic_id)
            && marks.contains_key(&[*x, *y])
        {
            tiles.entry([*x, *y]).or_default().push(quad);
        }
    }
    let mut strips = Vec::new();
    for (at, parts) in tiles {
        let (Some(first), Some(outline)) = (parts.first(), tile_outline(&parts, shape)) else {
            continue;
        };
        let sides = marks[&at];
        for side in Side::ALL {
            let color = match sides[side.index()] {
                Some(Move::Fall(_)) => FALL_MARK,
                Some(Move::Blocked) => BLOCKED_MARK,
                Some(Move::Step) | None => continue,
            };
            let Some(positions) = side_strip(outline, side, turns) else {
                continue;
            };
            strips.push(Quad {
                part: 0,
                positions,
                // The middle of the cell art, which is opaque white in
                // either projection: the strip is solid `color`.
                uvs: [[0.5, 0.5]; 4],
                color,
                grayscale: 0.0,
                glow: None,
                pickable: false,
                layer: Layer::World,
                depth,
                painter_order,
                ..**first
            });
        }
    }
    strips
}

/// The corners, clockwise, of the strip along `side` inside a tile drawn
/// with `outline`: the side's two drawn corners, then the same two moved
/// toward the drawn centre so that the inner edge runs parallel to the side
/// at most [`MOVEMENT_MARK_WIDTH`] inside it (a quarter of the centre's
/// distance from the side, when that is less). `None` for a side the centre
/// lies on (a tile with no area).
///
/// The outline's corners are the drawn tile's, clockwise from the one
/// between its `-x` and `-y` sides unturned. The plane's sides, clockwise,
/// are `-y`, `+x`, `+y`, `-x`; a view turned `turns` quarter turns
/// clockwise (ADR 0022) draws side `s` as edge `(s + turns) mod 4`.
pub fn side_strip(
    outline: TileOutline,
    side: tilewright_editor_ui::movement::Side,
    turns: u8,
) -> Option<[[f32; 2]; 4]> {
    use tilewright_editor_ui::movement::Side;
    let [c0, c1, c2, c3] = outline.corners;
    let plane = match side {
        Side::MinusY => 0,
        Side::PlusX => 1,
        Side::PlusY => 2,
        Side::MinusX => 3,
    };
    let (from, to) = match (plane + usize::from(turns % 4)) % 4 {
        0 => (c0, c1),
        1 => (c1, c2),
        2 => (c2, c3),
        _ => (c3, c0),
    };
    let centre = outline.centre;
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let length = dx.hypot(dy);
    let distance = ((centre[0] - from[0]) * dy - (centre[1] - from[1]) * dx).abs() / length;
    if !distance.is_finite() || distance <= f32::EPSILON {
        return None;
    }
    let width = MOVEMENT_MARK_WIDTH.min(distance / 4.0);
    // Scaling about the centre moves the side's line `width` toward it.
    let factor = 1.0 - width / distance;
    let inner = |[x, y]: [f32; 2]| {
        [
            centre[0] + factor * (x - centre[0]),
            centre[1] + factor * (y - centre[1]),
        ]
    };
    Some([from, to, inner(to), inner(from)])
}

/// [`sculpt_overlay`]'s marks, the centre one in `color`, at `scale` of
/// the tile.
fn ringed_marks(
    prepared: &PreparedPreview,
    cells: &BTreeSet<[i64; 2]>,
    shape: CellShape,
    color: [f32; 4],
    scale: f32,
) -> Vec<Quad> {
    if cells.is_empty() {
        return Vec::new();
    }
    let (depth, painter_order) = above_world(prepared);
    let mut tiles: BTreeMap<[i64; 2], Vec<&Quad>> = BTreeMap::new();
    for quad in prepared.cell_scene.quads() {
        if let Some(SelectionKey::Cell { x, y, .. }) = prepared.cell_picks.get(&quad.semantic_id)
            && cells.contains(&[*x, *y])
        {
            tiles.entry([*x, *y]).or_default().push(quad);
        }
    }
    let mut marks = Vec::new();
    for parts in tiles.into_values() {
        let Some(mark) = flat_mark(&parts, depth, painter_order, scale) else {
            continue;
        };
        let mark = Quad { color, ..mark };
        let [left, top] = mark.positions[0];
        let [right, bottom] = mark.positions[2];
        let rings = sculpt_ring((right - left) / 2.0, (bottom - top) / 2.0, shape)
            .map_or_else(Vec::new, |line| {
                vec![(2.0 * line, SCULPT_MARK_DARK), (line, SCULPT_MARK_LIGHT)]
            });
        for (width, color) in rings {
            marks.extend(
                grow(&[mark], width, shape)
                    .into_iter()
                    .map(|quad| Quad { color, ..quad }),
            );
        }
        marks.push(mark);
    }
    marks
}

/// The cells of `cells` that have no quad in the prepared cell scene, in
/// their order: tiles this view does not draw (a stored height so far from
/// the others that the tile is left out of the scene), which
/// [`sculpt_overlay`] therefore cannot mark.
pub fn undrawn_cells(prepared: &PreparedPreview, cells: &[[i64; 2]]) -> Vec<[i64; 2]> {
    let drawn: BTreeSet<[i64; 2]> = prepared
        .cell_scene
        .quads()
        .iter()
        .filter_map(|quad| match prepared.cell_picks.get(&quad.semantic_id) {
            Some(SelectionKey::Cell { x, y, .. }) => Some([*x, *y]),
            _ => None,
        })
        .collect();
    cells
        .iter()
        .copied()
        .filter(|cell| !drawn.contains(cell))
        .collect()
}

/// One flat quad over `parts`, the quads of one cell: the cell art (the
/// first part's texture, sampled whole) on the union bounds of the parts
/// scaled by `scale` about their centre, in [`SCULPT_MARK`] at `depth` and
/// `painter_order`.
fn flat_mark(parts: &[&Quad], depth: i16, painter_order: u32, scale: f32) -> Option<Quad> {
    let first = parts.first()?;
    let points = || parts.iter().flat_map(|quad| quad.positions);
    let (Some(left), Some(right), Some(top), Some(bottom)) = (
        points().map(|p| p[0]).reduce(f32::min),
        points().map(|p| p[0]).reduce(f32::max),
        points().map(|p| p[1]).reduce(f32::min),
        points().map(|p| p[1]).reduce(f32::max),
    ) else {
        return None;
    };
    let centre = [f32::midpoint(left, right), f32::midpoint(top, bottom)];
    let half = [(right - left) / 2.0 * scale, (bottom - top) / 2.0 * scale];
    let [near_x, far_x] = [centre[0] - half[0], centre[0] + half[0]];
    let [near_y, far_y] = [centre[1] - half[1], centre[1] + half[1]];
    Some(Quad {
        part: 0,
        positions: [
            [near_x, near_y],
            [far_x, near_y],
            [far_x, far_y],
            [near_x, far_y],
        ],
        uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        color: SCULPT_MARK,
        grayscale: 0.0,
        glow: None,
        pickable: false,
        layer: Layer::World,
        depth,
        painter_order,
        ..**first
    })
}

/// The place in the prepared World scene's draw order after its last World
/// quad: where badges and sculpt marks draw, above every tile and object.
fn above_world(prepared: &PreparedPreview) -> (i16, u32) {
    prepared
        .scene
        .quads()
        .iter()
        .filter(|quad| quad.layer == Layer::World)
        .map(|quad| (quad.depth, quad.painter_order))
        .max()
        .map_or((0, 0), |(depth, order)| (depth, order.saturating_add(1)))
}

/// Unpickable copies of the prepared cell quads of every cell `tint` gives
/// a colour, in that colour, placed in the World scene's draw order as
/// [`stroke_overlay`] describes.
fn world_ordered_copies(
    prepared: &PreparedPreview,
    tint: impl Fn(&SelectionKey) -> Option<[f32; 4]>,
) -> Vec<Quad> {
    let Some(slots) = prepared.cell_slots() else {
        return Vec::new();
    };
    prepared
        .cell_scene
        .quads()
        .iter()
        .filter_map(|quad| {
            let color = tint(prepared.cell_picks.get(&quad.semantic_id)?)?;
            let (depth, painter_order) = slots
                .get(&quad.semantic_id)
                .copied()
                .flatten()
                .unwrap_or((quad.depth.saturating_sub(1), 0));
            Some(Quad {
                color,
                grayscale: 0.0,
                glow: None,
                pickable: false,
                layer: Layer::World,
                depth,
                painter_order,
                ..*quad
            })
        })
        .collect()
}

/// The badge on a tile that holds an anchor: light, in the tile's first
/// corner (the leftmost vertex, the top one of two), outlined in
/// [`BADGE_DARK`].
pub const ANCHOR_BADGE: [f32; 4] = BADGE_LIGHT;
/// The badge on a tile that holds an object with a portal: dark, in the
/// tile's last corner (the rightmost vertex, the top one of two), outlined
/// in [`BADGE_LIGHT`].
pub const PORTAL_BADGE: [f32; 4] = BADGE_DARK;
/// The two badge tones; each badge is outlined in the other one, so either
/// reads on light and on dark ground.
pub const BADGE_LIGHT: [f32; 4] = [0.97, 0.97, 0.94, 1.0];
pub const BADGE_DARK: [f32; 4] = [0.10, 0.10, 0.16, 1.0];
/// A badge is its tile's shape scaled by this much toward its corner.
const BADGE_SCALE: f32 = 0.22;
/// The corner a badge is scaled toward sits this far in from the tile's
/// vertex toward the tile's centre, so the badge does not touch the edge.
const BADGE_INSET: f32 = 0.12;
/// Width of a badge's outline, in scene pixels.
pub const BADGE_OUTLINE: f32 = 1.0;

/// Which corner of its tile a badge takes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Corner {
    First,
    Last,
}

/// The badges: markers, not tints. On every tile of `anchors` a small light
/// copy of the tile's exact cell shape in its first corner, and on every
/// tile of `portals` a small dark one in its last corner, each scaled toward
/// a vertex of the tile so it stays inside the tile in either projection,
/// with a slightly larger copy of the other tone under it as an outline.
/// They are drawn above all World content (after the last World quad of the
/// prepared scene, and before effects and the interface), so an object on
/// the tile, even one covering the whole tile, never hides one. Unpickable:
/// the semantic, depth and coverage planes stay those of the World. They
/// need no cell slots, so they show even when the zone overlay cannot.
pub fn badge_overlay(
    prepared: &PreparedPreview,
    anchors: &BTreeSet<[i64; 2]>,
    portals: &BTreeSet<[i64; 2]>,
    shape: CellShape,
) -> Vec<Quad> {
    let (depth, painter_order) = above_world(prepared);
    let mut badges = Vec::new();
    for (tiles, corner, color, outline) in [
        (anchors, Corner::First, BADGE_LIGHT, BADGE_DARK),
        (portals, Corner::Last, BADGE_DARK, BADGE_LIGHT),
    ] {
        if tiles.is_empty() {
            continue;
        }
        let mut cells: BTreeMap<[i64; 2], Vec<Quad>> = BTreeMap::new();
        for quad in prepared.cell_scene.quads() {
            if let Some(SelectionKey::Cell { x, y, .. }) =
                prepared.cell_picks.get(&quad.semantic_id)
                && tiles.contains(&[*x, *y])
            {
                cells.entry([*x, *y]).or_default().push(Quad {
                    color,
                    grayscale: 0.0,
                    glow: None,
                    pickable: false,
                    layer: Layer::World,
                    depth,
                    painter_order,
                    ..*quad
                });
            }
        }
        for quads in cells.into_values() {
            let badge = shrink(quads, corner);
            // The outline first: copies in one slot draw in the order passed.
            badges.extend(
                grow(&badge, BADGE_OUTLINE, shape)
                    .into_iter()
                    .map(|quad| Quad {
                        color: outline,
                        ..quad
                    }),
            );
            badges.extend(badge);
        }
    }
    badges
}

/// The selection outline's generated textures take the resource identities
/// from here, one per band ([`outline_bands`]): above every identity the
/// editor derives, and below the shared text field's reserved ones.
pub const OUTLINE_RESOURCE: u64 = 0xffff_ffff_ffff_fe00;
/// All of them. The renderer's largest viewport, 8,192 pixels a side and
/// 16,777,216 in all, needs at most 64 bands.
pub const OUTLINE_RESOURCES: std::ops::Range<u64> = OUTLINE_RESOURCE..OUTLINE_RESOURCE + 256;
/// The outline's two rings around the selection's art: a light one against
/// it and a dark one around that, so it shows over any art. Their widths
/// are in outline units (one logical pixel).
pub const OUTLINE_LIGHT: [u8; 4] = [255, 214, 92, 255];
pub const OUTLINE_DARK: [u8; 4] = [20, 22, 34, 255];
const OUTLINE_LIGHT_WIDTH: u32 = 2;
const OUTLINE_DARK_WIDTH: u32 = 1;
/// The most pixels of one band: far under the renderer's texture bound.
const OUTLINE_BAND_PIXELS: u32 = 1 << 20;

/// One horizontal band of a selection's outline, as an `ATX1` texture to
/// draw pixel for pixel at `left, top`.
pub struct OutlineBand {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
    pub digest: Digest256,
}

/// Lowers each of `steps`, `columns` wide, to its distance from the nearest
/// 0, in steps to any of a pixel's eight neighbours, or leaves the bound it
/// holds: two passes, each from the neighbours already known. The outermost
/// pixels keep their values.
fn spread(steps: &mut [u32], columns: usize) {
    let rows = steps.len() / columns;
    for row in 1..rows - 1 {
        let (above, here) = steps.split_at_mut(row * columns);
        let above = &above[(row - 1) * columns..];
        let mut before = here[0];
        for (step, above) in here[1..columns].iter_mut().zip(above.windows(3)) {
            let nearest = before.min(above[0]).min(above[1]).min(above[2]);
            *step = (*step).min(nearest + 1);
            before = *step;
        }
    }
    for row in (1..rows - 1).rev() {
        let (here, below) = steps.split_at_mut((row + 1) * columns);
        let here = &mut here[row * columns..];
        let mut after = here[columns - 1];
        let inner = here[1..columns - 1].iter_mut();
        for (step, below) in inner.zip(below[..columns].windows(3)).rev() {
            let nearest = after.min(below[0]).min(below[1]).min(below[2]);
            *step = (*step).min(nearest + 1);
            after = *step;
        }
    }
}

/// The rings around the pixels of `silhouette`, clipped to a viewport of
/// `size`: only pixels its art does not cover are coloured, so the art
/// itself is unchanged, and gaps in it narrower than the rings stay clear.
/// `unit` is the outline unit in scene pixels. Bands without a ring pixel
/// are left out, and so is art outside the viewport.
pub fn outline_bands(
    silhouette: &tilewright_editor_preview::Silhouette,
    size: (u32, u32),
    unit: u32,
) -> Vec<OutlineBand> {
    let light = OUTLINE_LIGHT_WIDTH * unit;
    let reach = light + OUTLINE_DARK_WIDTH * unit;
    let left = silhouette.left.saturating_sub(reach);
    let top = silhouette.top.saturating_sub(reach);
    let end = |start: u32, length: u32, bound: u32| {
        start
            .saturating_add(length)
            .saturating_add(reach)
            .min(bound)
    };
    let right = end(silhouette.left, silhouette.width, size.0);
    let bottom = end(silhouette.top, silhouette.height, size.1);
    if right <= left || bottom <= top {
        return Vec::new();
    }
    let (width, height) = (right - left, bottom - top);
    // Worked out on the whole box of the art in the view and `far` pixels
    // more on each side, past the viewport too, so for that art its edge
    // changes nothing; art outside the view is not in the silhouette. Only
    // the bands are cut to the viewport.
    let far = reach + 1;
    let pad = far as usize;
    let art_columns = silhouette.width as usize;
    let columns = art_columns + 2 * pad;
    let mut steps = vec![far; columns * (silhouette.height as usize + 2 * pad)];
    let art = silhouette.covered.chunks(art_columns.max(1));
    for (row, art) in steps.chunks_mut(columns).skip(pad).zip(art) {
        for (step, covered) in row[pad..].iter_mut().zip(art) {
            if *covered {
                *step = 0;
            }
        }
    }
    spread(&mut steps, columns);
    // The art grown by the rings, then shrunk by as much: what is still
    // inside is art or a gap too narrow for them.
    let mut inside: Vec<u32> = steps
        .iter()
        .map(|step| if *step > reach { 0 } else { far })
        .collect();
    spread(&mut inside, columns);
    for (step, inside) in steps.iter_mut().zip(inside) {
        if inside > reach {
            *step = 0;
        }
    }
    let first_row = pad - (silhouette.top - top) as usize;
    let first_column = pad - (silhouette.left - left) as usize;
    let shown: Vec<u32> = steps
        .chunks(columns)
        .skip(first_row)
        .take(height as usize)
        .flat_map(|row| &row[first_column..first_column + width as usize])
        .copied()
        .collect();
    let rows = (OUTLINE_BAND_PIXELS / width).max(1);
    (0_u32..)
        .zip(shown.chunks(rows as usize * width as usize))
        .filter(|(_, band)| band.iter().any(|step| (1..=reach).contains(step)))
        .map(|(index, band)| {
            let height = u32::try_from(band.len() / width as usize).unwrap_or(rows);
            let pixels: Vec<[u8; 4]> = band
                .iter()
                .map(|step| match *step {
                    0 => [0; 4],
                    step if step <= light => OUTLINE_LIGHT,
                    step if step <= reach => OUTLINE_DARK,
                    _ => [0; 4],
                })
                .collect();
            let (bytes, digest) =
                tilewright_render_testkit::texture_envelope(width, height, &pixels);
            OutlineBand {
                left,
                top: top + index * rows,
                width,
                height,
                bytes,
                digest,
            }
        })
        .collect()
}

/// The unpickable quad that draws an outline band's `texture` pixel for
/// pixel with its corner at `left, top`, above the World
/// ([`raise_outline`]).
#[allow(clippy::cast_precision_loss)] // Pixels of a viewport.
pub fn outline_quad(texture: &tilewright_render_world::TextureRef, left: u32, top: u32) -> Quad {
    let (right, bottom) = (left + texture.width, top + texture.height);
    Quad {
        semantic_id: SemanticId(1),
        part: 0,
        resource_id: texture.id,
        resource_revision: texture.revision,
        resource_digest: texture.digest,
        frame: None,
        positions: [
            [left as f32, top as f32],
            [right as f32, top as f32],
            [right as f32, bottom as f32],
            [left as f32, bottom as f32],
        ],
        uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        depth: 0,
        painter_order: 0,
        color: [1.0; 4],
        grayscale: 0.0,
        glow: None,
        pickable: false,
        sampling: Sampling::Nearest,
        layer: Layer::World,
    }
}

/// Puts an outline's quads above every tile and object of `prepared`, in
/// the slot the badges and sculpt marks share.
pub fn raise_outline(prepared: &PreparedPreview, quads: &mut [Quad]) {
    if quads.is_empty() {
        return;
    }
    let (depth, painter_order) = above_world(prepared);
    for quad in quads {
        (quad.depth, quad.painter_order) = (depth, painter_order);
    }
}

/// What a cell shows: its reference art fills the whole cell in a top-down
/// view, and is the diamond inscribed in the cell's bounds (corners at the
/// midpoints of their sides) in an isometric one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CellShape {
    Square,
    Diamond,
}

/// `quads`, the parts of one cell, scaled uniformly about the centre of
/// their union bounds so that every edge of the whole cell's visible shape
/// (see [`CellShape`]) moves at least `width` outward, measured
/// perpendicular to the edge. The shape is taken once from the union bounds,
/// never per part: on bent isometric ground a cell is a mesh of sub-quads,
/// whose own small shapes would blow the factor up. An edge at distance `d`
/// from the centre moves `(f - 1) d`; with half-extents `a` and `b`, the
/// nearest edge is `min(a, b)` away for a square and `a b / hypot(a, b)` for
/// the diamond, and `f = 1 + width / nearest` moves it exactly `width`. On a
/// square tile the outline is `width` on every side; on a diamond it is
/// `width` across each slanted edge (wider along the axes, about 2.2 times
/// horizontally on a 2:1 diamond).
fn grow(quads: &[Quad], width: f32, shape: CellShape) -> Vec<Quad> {
    let points = || quads.iter().flat_map(|quad| quad.positions);
    let (Some(left), Some(right), Some(top), Some(bottom)) = (
        points().map(|p| p[0]).reduce(f32::min),
        points().map(|p| p[0]).reduce(f32::max),
        points().map(|p| p[1]).reduce(f32::min),
        points().map(|p| p[1]).reduce(f32::max),
    ) else {
        return Vec::new();
    };
    let centre = [f32::midpoint(left, right), f32::midpoint(top, bottom)];
    let nearest = nearest_edge((right - left) / 2.0, (bottom - top) / 2.0, shape);
    if nearest.is_nan() || nearest <= f32::EPSILON {
        return quads.to_vec();
    }
    let factor = 1.0 + width / nearest;
    quads
        .iter()
        .map(|quad| Quad {
            positions: quad.positions.map(|p| {
                [
                    centre[0] + factor * (p[0] - centre[0]),
                    centre[1] + factor * (p[1] - centre[1]),
                ]
            }),
            ..*quad
        })
        .collect()
}

/// The quads of one tile scaled by [`BADGE_SCALE`] toward its `corner`.
fn shrink(quads: Vec<Quad>, corner: Corner) -> Vec<Quad> {
    let points = || quads.iter().flat_map(|quad| quad.positions);
    // Leftmost then topmost; rightmost then topmost.
    let vertex = match corner {
        Corner::First => points().min_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1]))),
        Corner::Last => points().max_by(|a, b| a[0].total_cmp(&b[0]).then(b[1].total_cmp(&a[1]))),
    };
    let Some(vertex) = vertex else {
        return Vec::new();
    };
    #[allow(clippy::cast_precision_loss)]
    let count = points().count() as f32;
    let centre = points().fold([0.0, 0.0], |sum, p| [sum[0] + p[0], sum[1] + p[1]]);
    let centre = [centre[0] / count, centre[1] / count];
    let fixed = [
        vertex[0] + BADGE_INSET * (centre[0] - vertex[0]),
        vertex[1] + BADGE_INSET * (centre[1] - vertex[1]),
    ];
    quads
        .into_iter()
        .map(|quad| Quad {
            positions: quad.positions.map(|p| {
                [
                    fixed[0] + BADGE_SCALE * (p[0] - fixed[0]),
                    fixed[1] + BADGE_SCALE * (p[1] - fixed[1]),
                ]
            }),
            ..quad
        })
        .collect()
}

/// The zone overlay: unpickable copies of the prepared cell quads of every
/// tile that has a tint in `tints` (keyed by plane tile), in that tint,
/// placed in the World scene's draw order exactly like the stroke preview
/// ([`stroke_overlay`]): each draws directly after its tile's terrain and
/// before anything the World draws later, so a tint never covers an object
/// or a nearer tile, and the part of a tile an object hides shows no tint.
/// Composed before the stroke preview, a preview mark of the same cell
/// draws over the tint. Tiles without a tint get no quad.
pub fn zone_overlay(prepared: &PreparedPreview, tints: &BTreeMap<[i64; 2], [f32; 4]>) -> Vec<Quad> {
    tile_overlay(prepared, |at| tints.get(&at).copied())
}

/// Unpickable copies of the prepared cell quads of every tile `tint` gives
/// a colour (by plane tile), in that colour, in the World scene's draw order
/// exactly like [`zone_overlay`].
pub fn tile_overlay(
    prepared: &PreparedPreview,
    tint: impl Fn([i64; 2]) -> Option<[f32; 4]>,
) -> Vec<Quad> {
    world_ordered_copies(prepared, |key| match key {
        SelectionKey::Cell { x, y, .. } => tint([*x, *y]),
        SelectionKey::Object { .. } => None,
    })
}

/// Logical rectangle of a row's colour swatch: the thumbnail box.
pub fn swatch_rect(row: Rect) -> Option<Rect> {
    let square = row.height.checked_sub(2 * THUMBNAIL_INSET)?;
    (square > 0 && row.width >= thumbnail_indent(row.height)).then_some(Rect {
        x: row.x + THUMBNAIL_INSET,
        y: row.y + THUMBNAIL_INSET,
        width: square,
        height: square,
    })
}

/// Whether `text` fits a row of `width` by `height` logical pixels whole,
/// by the same measure [`fit_text`] cuts with.
pub fn fits(system: &mut TextSystem, text: &str, width: u32, height: u32) -> bool {
    fit_text(system, text, width, height) == text
}

/// Text naming the identifier `id` that keeps it distinguishable in a row
/// of `width` by `height`: the first `(prefix, suffix)` of `variants` whose
/// whole text fits; else the last variant's prefix and as much of `id` as
/// fits, elided in the middle so its head and its tail both stay.
/// Hierarchical ids share prefixes, so cutting only the end would hide what
/// tells two of them apart.
pub fn fit_id(
    system: &mut TextSystem,
    id: &str,
    variants: &[(String, String)],
    width: u32,
    height: u32,
) -> String {
    for (prefix, suffix) in variants {
        let text = format!("{prefix}{id}{suffix}");
        if fits(system, &text, width, height) {
            return text;
        }
    }
    let prefix = variants.last().map_or("", |(prefix, _)| prefix.as_str());
    middle_elided(system, prefix, id, "", width, height)
}

/// `prefix`, the identifier `id` and `suffix`, fitted to the row: a long id
/// is elided in the middle and both ends are kept whole.
pub fn fit_between(
    system: &mut TextSystem,
    (prefix, id, suffix): (&str, &str, &str),
    width: u32,
    height: u32,
) -> String {
    let text = format!("{prefix}{id}{suffix}");
    if fits(system, &text, width, height) {
        return text;
    }
    middle_elided(system, prefix, id, suffix, width, height)
}

/// `name` and `suffix`, fitted to the row: a long name is elided in the
/// middle and the suffix kept whole.
pub fn fit_name(
    system: &mut TextSystem,
    name: &str,
    suffix: &str,
    width: u32,
    height: u32,
) -> String {
    fit_between(system, ("", name, suffix), width, height)
}

/// `prefix`, the longest middle elision of `id` that fits and `suffix`,
/// keeping as many characters of the tail as of the head, or one more.
fn middle_elided(
    system: &mut TextSystem,
    prefix: &str,
    id: &str,
    suffix: &str,
    width: u32,
    height: u32,
) -> String {
    let chars: Vec<char> = id.chars().collect();
    let elide = |kept: usize| {
        let head = kept / 2;
        let tail = kept - head;
        format!(
            "{prefix}{}...{}{suffix}",
            chars[..head].iter().collect::<String>(),
            chars[chars.len() - tail..].iter().collect::<String>()
        )
    };
    // Largest kept count that fits, by bisection over 0..len.
    let (mut low, mut high) = (0, chars.len());
    if !fits(system, &elide(0), width, height) {
        return fit_text(system, &format!("{prefix}{id}{suffix}"), width, height);
    }
    while low + 1 < high {
        let middle = usize::midpoint(low, high);
        if fits(system, &elide(middle), width, height) {
            low = middle;
        } else {
            high = middle;
        }
    }
    elide(low)
}

/// `Path: ` and a zone chain, outermost first, joined by ` > `, fitted to
/// the row: the outer zones give way to `...` first; the last (the tile's
/// own) zone is kept whole, or elided in its middle when even it alone does
/// not fit.
pub fn fit_path(system: &mut TextSystem, path: &[String], width: u32, height: u32) -> String {
    let whole = format!("Path: {}", path.join(" > "));
    if fits(system, &whole, width, height) || path.is_empty() {
        return whole;
    }
    for start in 1..path.len() {
        let text = format!("Path: ... > {}", path[start..].join(" > "));
        if fits(system, &text, width, height) {
            return text;
        }
    }
    let prefix = if path.len() > 1 {
        "Path: ... > "
    } else {
        "Path: "
    };
    middle_elided(system, prefix, &path[path.len() - 1], "", width, height)
}

pub fn text_size(height: u32) -> f32 {
    if height <= 22 { 14.0 } else { 18.0 }
}

/// The look of the text field row, in logical pixels: the shared text field
/// is styled from these values (`shared_field::layout_options`), so it keeps
/// the editor's text inset, sizes and colours.
///
/// The open draft's field row height; its text is `text_size` of it.
pub const FIELD_ROW_HEIGHT: u32 = 30;
/// Where a row's text starts, from the row's top left corner.
pub const TEXT_INSET: [f32; 2] = [4.0, 1.0];
/// The field's text scrolls left once the caret would pass the row's
/// width less this.
pub const FIELD_SCROLL_MARGIN: f32 = 12.0;
/// The width of the renderer's caret (`UnicodeLayout::caret`).
pub const CARET_WIDTH: f32 = 1.0;
/// Enabled row text.
pub const TEXT_COLOR: [f32; 4] = [0.91, 0.94, 0.98, 1.0];
/// The fill of an active row: the open field's row, a chosen tool.
pub const ACTIVE_ROW_COLOR: [f32; 4] = [0.12, 0.32, 0.47, 1.0];
/// The field's selection, caret and input method underline.
pub const FIELD_ACCENT: [f32; 4] = [0.28, 0.48, 0.66, 1.0];

/// Elision uses shared shaped measurements and original grapheme boundaries.
#[allow(clippy::cast_precision_loss)]
pub fn fit_text(system: &mut TextSystem, text: &str, width: u32, height: u32) -> String {
    let available = width.saturating_sub(8) as f32;
    let size = text_size(height);
    let Ok(layout) = system.layout(text, size, None) else {
        return "Text unavailable".into();
    };
    if layout.size()[0] <= available {
        return text.into();
    }
    fitted_end(system, &layout, size, available, "...")
        .map_or_else(String::new, |end| format!("{}...", &text[..end]))
}
#[allow(clippy::cast_precision_loss)]
pub fn wrap_text(system: &mut TextSystem, text: &str, width: u32, height: u32) -> Vec<String> {
    let available = width.saturating_sub(8) as f32;
    let mut remaining = text;
    let mut lines = Vec::new();
    while !remaining.is_empty() && lines.len() < 256 {
        let size = text_size(height);
        let Ok(layout) = system.layout(remaining, size, None) else {
            break;
        };
        let end = if layout.size()[0] <= available {
            Some(remaining.len())
        } else {
            fitted_end(system, &layout, size, available, "")
        };
        let Some(end) = end.filter(|end| *end > 0) else {
            break;
        };
        lines.push(remaining[..end].into());
        remaining = &remaining[end..];
    }
    lines
}
/// At most logarithmically many shared shaping requests, independent of bidi
/// glyph order. Contextual shaping need not make widths monotonic: every kept
/// candidate is measured and fits; the search may conservatively elide extra.
fn fitted_end(
    system: &mut TextSystem,
    layout: &UnicodeLayout,
    size: f32,
    available: f32,
    suffix: &str,
) -> Option<usize> {
    let mut ranges: Vec<_> = layout
        .clusters()
        .iter()
        .map(|cluster| cluster.bytes.clone())
        .collect();
    ranges.sort_by_key(|range| range.start);
    let (mut next, mut occupied_end) = (0, 0);
    let mut cuts = Vec::new();
    for &byte in layout.grapheme_boundaries() {
        while next < ranges.len() && ranges[next].start < byte {
            occupied_end = occupied_end.max(ranges[next].end);
            next += 1;
        }
        if occupied_end <= byte {
            cuts.push(byte);
        }
    }
    let (mut low, mut high, mut best) = (0, cuts.len(), None);
    while low < high {
        let middle = low + (high - low) / 2;
        let end = cuts[middle];
        let candidate = format!("{}{suffix}", &layout.text()[..end]);
        if system
            .layout(&candidate, size, None)
            .is_ok_and(|candidate| candidate.size()[0] <= available)
        {
            best = Some(end);
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    best
}
#[cfg(test)]
fn cluster_boundary(layout: &UnicodeLayout, byte: usize) -> bool {
    !layout
        .clusters()
        .iter()
        .any(|cluster| cluster.bytes.start < byte && byte < cluster.bytes.end)
}

pub fn renderer_cursor(cursor: tilewright_editor_ui::text_input::TextCursor) -> TextCursor {
    TextCursor {
        byte: cursor.byte,
        affinity: match cursor.affinity {
            tilewright_editor_ui::text_input::TextAffinity::Before => TextAffinity::Before,
            tilewright_editor_ui::text_input::TextAffinity::After => TextAffinity::After,
        },
    }
}
pub fn model_cursor(cursor: TextCursor) -> tilewright_editor_ui::text_input::TextCursor {
    tilewright_editor_ui::text_input::TextCursor {
        byte: cursor.byte,
        affinity: match cursor.affinity {
            TextAffinity::Before => tilewright_editor_ui::text_input::TextAffinity::Before,
            TextAffinity::After => tilewright_editor_ui::text_input::TextAffinity::After,
        },
    }
}

#[allow(clippy::cast_precision_loss)]
fn rect(rect: Rect) -> UiRect {
    // SDL dimensions are constrained by SceneLimits before scene construction.
    UiRect {
        x: rect.x as f32,
        y: rect.y as f32,
        width: rect.width as f32,
        height: rect.height as f32,
    }
}

fn paint(next: &mut u32, order: u32, color: [f32; 4]) -> Result<UiPaint> {
    let id = next
        .checked_add(1)
        .ok_or(CompositionError::SemanticIdentityExhausted)?;
    *next = id;
    Ok(UiPaint {
        semantic_id: SemanticId(id),
        painter_order: order,
        color,
    })
}

/// The background of a control or active row.
fn row_background<'a>(
    widget: &Widget,
    identity: &mut u32,
    order: u32,
) -> Result<Option<UiPrimitive<'a>>> {
    if widget.control.is_none() && !widget.active {
        return Ok(None);
    }
    let color = if widget.active {
        ACTIVE_ROW_COLOR
    } else if widget.enabled {
        [0.14, 0.18, 0.24, 1.0]
    } else {
        [0.09, 0.11, 0.14, 1.0]
    };
    let bounds = rect(widget.layout);
    Ok(Some(UiPrimitive::Solid {
        bounds,
        clip: bounds,
        paint: paint(identity, order, color)?,
        pickable: false,
    }))
}

/// A legend row's colour swatch, above the row's background.
fn swatch<'a>(widget: &Widget, identity: &mut u32, order: u32) -> Result<Vec<UiPrimitive<'a>>> {
    let (Some(color), Some(square)) = (widget.swatch, swatch_rect(widget.layout)) else {
        return Ok(Vec::new());
    };
    let mut primitives = Vec::new();
    let inner = match widget.swatch_outline {
        // The frame first: primitives of one order draw in identity order.
        Some(outline) if square.width > 2 && square.height > 2 => {
            primitives.push(UiPrimitive::Solid {
                bounds: rect(square),
                clip: rect(widget.layout),
                paint: paint(identity, order, outline)?,
                pickable: false,
            });
            Rect {
                x: square.x + 1,
                y: square.y + 1,
                width: square.width - 2,
                height: square.height - 2,
            }
        }
        _ => square,
    };
    primitives.push(UiPrimitive::Solid {
        bounds: rect(inner),
        clip: rect(widget.layout),
        paint: paint(identity, order, color)?,
        pickable: false,
    });
    Ok(primitives)
}

#[allow(clippy::cast_precision_loss)]
fn display_list(ui: &WorkspaceUi, mut identity: u32) -> Result<Vec<UiPrimitive<'_>>> {
    let mut primitives = Vec::new();
    for bounds in [
        Rect {
            x: 0,
            y: 0,
            width: ui.logical_size().0,
            height: ui.logical_viewport.y,
        },
        ui.logical_sidebar,
        ui.logical_details,
    ] {
        let bounds = rect(bounds);
        primitives.push(UiPrimitive::Solid {
            bounds,
            clip: bounds,
            paint: paint(&mut identity, 0, [0.065, 0.08, 0.11, 1.0])?,
            pickable: false,
        });
    }
    for (index, widget) in ui.widgets.iter().enumerate() {
        // The shared field draws its own row (`shared_field::compose`).
        if widget.shared {
            continue;
        }
        let bounds = rect(widget.layout);
        let order = u32::try_from(index)
            .ok()
            .and_then(|index| index.checked_mul(2))
            .and_then(|index| index.checked_add(1))
            .ok_or(CompositionError::PainterOrderExhausted)?;
        primitives.extend(row_background(widget, &mut identity, order)?);
        let color = if widget.enabled {
            TEXT_COLOR
        } else {
            [0.50, 0.56, 0.63, 1.0]
        };
        primitives.extend(swatch(widget, &mut identity, order)?);
        let mut origin = [bounds.x + TEXT_INSET[0], bounds.y + TEXT_INSET[1]];
        if widget.thumbnail.is_some() || widget.swatch.is_some() {
            // Text sits beside the thumbnail, centred on a 26 px text row.
            origin[0] += thumbnail_indent(widget.layout.height) as f32;
            origin[1] += (widget.layout.height.saturating_sub(26) / 2) as f32;
        }
        primitives.push(UiPrimitive::Text {
            origin,
            clip: bounds,
            paint: paint(&mut identity, order + 1, color)?,
            font: builtin::FONT_ID,
            size: text_size(widget.layout.height),
            text: &widget.text,
        });
    }
    Ok(primitives)
}

/// [`compose_with_overlay`] with no overlay and the renderer's scene limits.
#[cfg(test)]
pub fn compose(
    system: &mut TextSystem,
    ui: &WorkspaceUi,
    world: &SceneBundle,
    resources: Arc<dyn ResourceProvider>,
) -> Result<Presentation> {
    compose_with_overlay(system, ui, world, resources, &[], SceneLimits::default())
}

/// The highest World resource identity a frame samples, above which the
/// interface's own identities start. Thumbnails, and the ghosts of a
/// terrain edit's derived tiles in `overlay`, reuse ready World textures
/// that need not be in the World scene, so they count. Overlay copies of
/// the cell scene sample the cell reference art at the top of the range,
/// which the World resources serve, and the selection's outline its own
/// reserved identities; both are left out.
fn highest_resource(world: &SceneBundle, thumbnails: &[Quad], overlay: &[Quad]) -> u64 {
    world
        .quads()
        .iter()
        .chain(thumbnails)
        .chain(overlay.iter().filter(|quad| {
            quad.resource_id != tilewright_editor_preview::CELL_REFERENCE_RESOURCE
                && !OUTLINE_RESOURCES.contains(&quad.resource_id.0)
        }))
        .map(|quad| quad.resource_id.0)
        .max()
        .unwrap_or(0)
}

/// [`compose`] with `overlay` quads (see [`stroke_overlay`]), within
/// `limits`. The overlay keeps its geometry, resource, layer, depth and
/// painter order; it gets fresh semantic identities above the World's, so
/// it sorts after World quads of the same order, and must sample textures
/// `resources` serves. The World quads are copied unchanged.
pub fn compose_with_overlay(
    system: &mut TextSystem,
    ui: &WorkspaceUi,
    world: &SceneBundle,
    resources: Arc<dyn ResourceProvider>,
    overlay: &[Quad],
    limits: SceneLimits,
) -> Result<Presentation> {
    if (world.viewport().width, world.viewport().height) != ui.size {
        return Err(CompositionError::TargetMismatch);
    }
    let mut identity = world
        .quads()
        .iter()
        .map(|quad| quad.semantic_id.0)
        .max()
        .unwrap_or(0);
    let overlay = overlay
        .iter()
        .map(|quad| {
            identity = identity
                .checked_add(1)
                .ok_or(CompositionError::SemanticIdentityExhausted)?;
            Ok(Quad {
                semantic_id: SemanticId(identity),
                part: 0,
                pickable: false,
                ..*quad
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let thumbnails = thumbnail_quads(ui, identity)?;
    let resource = highest_resource(world, &thumbnails, &overlay);
    let solid = UiTexture {
        id: ResourceId(
            resource
                .checked_add(1)
                .ok_or(CompositionError::ResourceIdentityExhausted)?,
        ),
        revision: 1,
        digest: Digest256(builtin::SOLID_SHA256),
    };
    let first_resource = resource
        .checked_add(2)
        .ok_or(CompositionError::ResourceIdentityExhausted)?;
    // The shared field's reserved IDs lie far above any ID derived here.
    debug_assert!(first_resource < crate::shared_field::RESERVED_RESOURCES);
    let identity = thumbnails
        .last()
        .map_or(identity, |quad| quad.semantic_id.0);
    let primitives = display_list(ui, identity)?;
    let logical = ui.logical_size();
    let compiled = system
        .compile(
            UiViewport {
                logical_size: [logical.0, logical.1],
                physical_size: [ui.size.0, ui.size.1],
            },
            UiDisplayList {
                primitives: &primitives,
            },
            solid,
            first_resource,
            UiLimits::default(),
        )
        .map_err(CompositionError::Text)?;
    // The overlay samples World-provided textures (the cell reference art
    // has the largest identity), so interface textures must not reuse one.
    if overlay.iter().any(|quad| {
        quad.resource_id == solid.id
            || compiled
                .resources
                .iter()
                .any(|texture| texture.identity.id == quad.resource_id)
    }) {
        return Err(CompositionError::ResourceIdentityExhausted);
    }
    let scene = SceneBundle::from_quads(
        world.revision(),
        world.clock_millis(),
        world.viewport(),
        world.clear_color(),
        world
            .quads()
            .iter()
            .copied()
            .chain(overlay)
            .chain(thumbnails)
            .chain(compiled.quads),
        limits,
    )
    .map_err(CompositionError::Scene)?;
    Ok(Presentation {
        scene,
        resources: Arc::new(Resources {
            world: resources,
            textures: compiled.resources,
            solid,
        }),
        unsupported_runs: compiled.unsupported.len(),
        // The shared field's geometry, once it is drawn (`PreparedField::attach`).
        editable: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Missing;
    impl ResourceProvider for Missing {
        fn load(&self, _: ResourceRequest) -> std::result::Result<ResourceBlob, ResourceError> {
            Err(ResourceError::NotFound)
        }
    }
    #[test]
    fn immutable_unicode_resources_validate_complete_identity_and_budget() {
        use sha2::{Digest, Sha256};
        let digest: [u8; 32] = Sha256::digest([1_u8, 2, 3]).into();
        let identity = UiTexture {
            id: ResourceId(100),
            revision: 4,
            digest: Digest256(digest),
        };
        let resources = Resources {
            world: Arc::new(Missing),
            textures: vec![UnicodeTexture {
                identity,
                bytes: Arc::from([1_u8, 2, 3]),
            }],
            solid: UiTexture {
                id: ResourceId(101),
                revision: 1,
                digest: Digest256(builtin::SOLID_SHA256),
            },
        };
        let request = ResourceRequest {
            id: identity.id,
            revision: identity.revision,
            digest: identity.digest,
            maximum_bytes: 100,
        };
        assert_eq!(resources.load(request).unwrap().bytes(), &[1, 2, 3]);
        assert_eq!(
            resources.load(ResourceRequest {
                revision: 3,
                ..request
            }),
            Err(ResourceError::DigestMismatch)
        );
        assert_eq!(
            resources.load(ResourceRequest {
                maximum_bytes: 1,
                ..request
            }),
            Err(ResourceError::LimitExceeded)
        );
        assert_eq!(
            resources.load(ResourceRequest {
                id: ResourceId(102),
                ..request
            }),
            Err(ResourceError::NotFound)
        );
    }
    fn texture(id: u64, width: u32, height: u32) -> tilewright_render_world::TextureRef {
        tilewright_render_world::TextureRef {
            id: ResourceId(id),
            revision: 1,
            digest: Digest256([7; 32]),
            width,
            height,
        }
    }
    fn row(y: u32) -> Rect {
        Rect {
            x: 970,
            y,
            width: 300,
            height: 26,
        }
    }
    #[test]
    fn thumbnails_fit_their_row_box_keep_aspect_and_snap_to_whole_pixels() {
        let ui = WorkspaceUi::new((1280, 800), (1280, 800));
        let clip = ui.logical_sidebar;
        // The box is 22x22 at (972, 102). Tall art fills its height.
        assert_eq!(
            thumbnail_rect(&ui, row(100), clip, (24, 40)),
            Some(Rect {
                x: 976,
                y: 102,
                width: 13,
                height: 22
            })
        );
        // Wide art fills its width, rounded to nearest, and is centred.
        assert_eq!(
            thumbnail_rect(&ui, row(100), clip, (28, 24)),
            Some(Rect {
                x: 972,
                y: 103,
                width: 22,
                height: 19
            })
        );
        // Square and tiny art fill the box; a 1x64 sliver keeps one pixel.
        assert_eq!(
            thumbnail_rect(&ui, row(100), clip, (4, 4)).map(|r| (r.width, r.height)),
            Some((22, 22))
        );
        assert_eq!(
            thumbnail_rect(&ui, row(100), clip, (1, 64)).map(|r| (r.width, r.height)),
            Some((1, 22))
        );
        assert_eq!(thumbnail_rect(&ui, row(100), clip, (0, 4)), None);
        // At twice the pixel density the box is 44 physical pixels.
        let dense = WorkspaceUi::new((640, 400), (1280, 800));
        let dense_row = Rect {
            x: 330,
            y: 60,
            width: 300,
            height: 26,
        };
        assert_eq!(
            thumbnail_rect(&dense, dense_row, dense.logical_sidebar, (24, 40)),
            Some(Rect {
                x: 673,
                y: 124,
                width: 26,
                height: 44
            })
        );
    }
    #[test]
    fn rows_not_wholly_inside_the_sidebar_get_no_thumbnail() {
        let ui = WorkspaceUi::new((1280, 800), (1280, 800));
        let clip = ui.logical_sidebar;
        // The sidebar starts below the 48 px toolbar and ends at 800.
        assert!(thumbnail_rect(&ui, row(48), clip, (24, 24)).is_some());
        assert!(thumbnail_rect(&ui, row(47), clip, (24, 24)).is_none());
        assert!(thumbnail_rect(&ui, row(774), clip, (24, 24)).is_some());
        assert!(thumbnail_rect(&ui, row(775), clip, (24, 24)).is_none());
        // Left of the sidebar is the World view or the status panel.
        let left = Rect { x: 950, ..row(100) };
        assert!(thumbnail_rect(&ui, left, clip, (24, 24)).is_none());
        let narrow = Rect {
            width: 20,
            ..row(100)
        };
        assert!(thumbnail_rect(&ui, narrow, clip, (24, 24)).is_none());
    }
    #[test]
    #[allow(clippy::float_cmp)]
    fn thumbnail_quads_are_bounded_unpickable_and_above_their_row() {
        let mut ui = WorkspaceUi::new((1280, 4000), (1280, 4000));
        for index in 0..100 {
            ui.widget(row(56 + index * 28), "row", None, true, false);
            ui.widgets.last_mut().unwrap().thumbnail = Some(texture(3, 24, 24));
        }
        ui.widgets[1].enabled = false;
        let quads = thumbnail_quads(&ui, 10).unwrap();
        assert_eq!(quads.len(), MAX_THUMBNAILS);
        // Disabled rows draw their thumbnail grey and half transparent.
        assert_eq!(
            (quads[0].color, quads[0].grayscale),
            ([1.0, 1.0, 1.0, 1.0], 0.0)
        );
        assert_eq!(
            (quads[1].color, quads[1].grayscale),
            ([1.0, 1.0, 1.0, 0.5], 1.0)
        );
        for (index, quad) in quads.iter().enumerate() {
            assert!(!quad.pickable);
            assert_eq!(quad.layer, Layer::Interface);
            assert_eq!(quad.semantic_id.0, 11 + u32::try_from(index).unwrap());
            // Above the row background (2i+1), level with its text (2i+2).
            assert_eq!(quad.painter_order, u32::try_from(index * 2 + 2).unwrap());
            assert_eq!(quad.frame, None);
            for corner in quad.positions {
                assert_eq!(corner, corner.map(f32::round));
            }
        }
    }
    #[test]
    fn composed_ui_resources_start_above_thumbnail_textures() {
        let mut system = crate::font_pack::test_system();
        let mut ui = WorkspaceUi::new((320, 240), (320, 240));
        let at = Rect {
            x: 170,
            y: 90,
            width: 140,
            height: 26,
        };
        ui.widget(at, "lamp / item", None, true, false);
        ui.widgets.last_mut().unwrap().thumbnail = Some(texture(50, 16, 40));
        let world = tilewright_editor_preview::empty_scene(320, 240, 1).unwrap();
        let presentation = compose(&mut system, &ui, &world, Arc::new(Missing)).unwrap();
        let quads = presentation.scene.quads();
        let thumbnails: Vec<_> = quads
            .iter()
            .filter(|quad| quad.resource_id == ResourceId(50))
            .collect();
        assert_eq!(thumbnails.len(), 1);
        assert!(
            quads
                .iter()
                .filter(|quad| quad.resource_id != ResourceId(50))
                .all(|quad| quad.resource_id.0 > 50)
        );
        // Thumbnail and UI semantic identities are distinct.
        let identities: std::collections::BTreeSet<_> =
            quads.iter().map(|quad| quad.semantic_id).collect();
        assert!(identities.contains(&thumbnails[0].semantic_id));
        assert_eq!(
            quads
                .iter()
                .filter(|quad| quad.semantic_id == thumbnails[0].semantic_id)
                .count(),
            1
        );
    }
    #[test]
    fn elision_preserves_original_grapheme_and_shaping_cluster_boundaries() {
        let mut system = crate::font_pack::test_system();
        let text = "office e\u{301} العربية";
        let layout = system.layout(text, 18.0, None).unwrap();
        for width in 20..80 {
            let fitted = fit_text(&mut system, text, width, 26);
            if let Some(prefix) = fitted.strip_suffix("...") {
                assert!(layout.grapheme_boundaries().contains(&prefix.len()));
                assert!(cluster_boundary(&layout, prefix.len()));
            }
        }
    }
    #[test]
    fn long_label_elision_uses_bounded_shared_layout_requests() {
        let mut system = crate::font_pack::test_system();
        let text = "a".repeat(4096);
        let fitted = fit_text(&mut system, &text, 290, 26);
        assert!(fitted.ends_with("..."));
        assert!(
            system.cached_layouts() <= 15,
            "each retained trial is one shared shaping request"
        );
        assert!(system.layout(&fitted, 18.0, None).unwrap().size()[0] <= 282.0);
    }
}
