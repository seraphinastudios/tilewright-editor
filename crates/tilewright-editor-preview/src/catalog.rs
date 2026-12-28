// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::{PreviewError, PreviewLimits, ViewSpec, animation::CatalogAnimation, failure};
use std::collections::{BTreeMap, BTreeSet};
use tilewright_jsonc::{Document, Value};
use tilewright_render_world::{Anchor, Camera, Projection};
use tilewright_source::{DEFAULT_MIX, VariantChoice, World};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct EditingCapabilities {
    pub movable_uids: BTreeSet<String>,
    pub terrain: BTreeMap<String, BTreeSet<String>>,
    /// The ground grids whose `editing.terrain` entry has `erase: true`:
    /// the editor may write the empty value (no terrain) there, in the
    /// active view, as well as the entry's `values`. Every grid named here
    /// is a key of `terrain`. Absent or `false`, a grid cannot be erased.
    pub terrain_erase: BTreeSet<String>,
    pub fields: BTreeSet<(String, String)>,
    /// Optional `editing.objects`: one grant per prototype. Each lets the
    /// author delete and move objects of that prototype, change their draw
    /// order and sub-layer, and edit their named fields, but only of
    /// top-level objects in the active view (see
    /// [`PreviewCatalog::in_active_view`]); `layer` is the render layer a
    /// placed object will use.
    pub objects: BTreeMap<String, ObjectGrant>,
    /// Optional `editing.zones`. Absent, nothing about zones is granted.
    pub zones: ZoneGrant,
    /// Optional `editing.anchors`. Absent, nothing about anchors is granted.
    pub anchors: AnchorGrant,
    /// Optional `editing.palettes`: named weighted sets of terrain values
    /// for the scatter brush, keyed by name. Absent, there are none.
    pub palettes: BTreeMap<String, Palette>,
    /// Optional `editing.heights`: the range of tile heights the editor may
    /// write in the active view. Absent, heights cannot be edited.
    pub heights: Option<HeightGrant>,
    /// Optional `editing.stamps`: named groups of objects that Place mode
    /// puts down as one edit, keyed by name. Absent, there are none.
    pub stamps: BTreeMap<String, Stamp>,
    /// Optional `editing.scatters`: named settings of Place mode's object
    /// scatter brush, keyed by name. Absent, there are none.
    pub scatters: BTreeMap<String, ObjectScatter>,
    /// Optional `editing.area`: where edits may be made. Absent, the
    /// catalog's `view.bounds` alone.
    pub area: EditArea,
    /// Optional `editing.road_styles`: named road styles that a
    /// `draw_road` edit records by name, keyed by name. Absent, there are
    /// none.
    pub road_styles: BTreeMap<String, RoadStyle>,
}

/// Where a catalog lets edits be made (`editing.area`). The active view is
/// editable when it lies inside the area; elsewhere the desktop's moving
/// view window only shows the world.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EditArea {
    /// The catalog's own `view.bounds` (absent `editing.area`).
    #[default]
    View,
    /// `"plane"`: the whole plane of the view, on its spatial layer.
    Plane,
    /// `[x, y, width, height]`: a rectangle holding the catalog's view.
    Bounds([i64; 4]),
}

/// The editor's hard bound on a granted height: `editing.heights` must lie
/// within `-MAXIMUM_HEIGHT..=MAXIMUM_HEIGHT`. A plain sanity limit for the
/// arithmetic and the wire form, not a promise that a view can draw every
/// range inside it: what bent isometric ground can draw depends on the
/// ground art and the zoom, and choosing a range the project's views can
/// draw is the project's job (`decisions/0006-catalog-heights.md`).
pub const MAXIMUM_HEIGHT: i32 = 1024;

/// `editing.heights`: the editor may write tile heights from `min` to
/// `max`, both included, on the active view's plane and spatial layer.
/// Raising and lowering stop at the ends; a write outside is refused.
/// `-MAXIMUM_HEIGHT <= min < max <= MAXIMUM_HEIGHT`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HeightGrant {
    pub min: i32,
    pub max: i32,
}
impl HeightGrant {
    /// Whether `height` is in the granted range.
    pub fn contains(self, height: i32) -> bool {
        (self.min..=self.max).contains(&height)
    }
}

/// Most palettes one catalog may name.
pub const MAXIMUM_PALETTES: usize = 32;
/// Most entries (values) one palette may hold.
pub const MAXIMUM_PALETTE_ENTRIES: usize = 32;
/// Most bytes of a palette name.
pub const MAXIMUM_PALETTE_NAME_BYTES: usize = 64;
/// The largest weight of one palette entry; the smallest is 1.
pub const MAXIMUM_PALETTE_WEIGHT: u32 = 10_000;

/// One `editing.palettes` entry: a weighted set of terrain values the
/// catalog grants on one ground grid. The scatter brush draws one of them
/// for each cell it covers, each value as often as its weight says.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Palette {
    /// The ground grid every value is granted on (`editing.terrain`).
    pub grid: String,
    /// Each value and its weight, from 1 to [`MAXIMUM_PALETTE_WEIGHT`],
    /// in increasing byte order of the value: the order the catalog lists
    /// them in does not matter.
    pub entries: BTreeMap<String, u32>,
}
impl Palette {
    /// The sum of the weights: at most [`MAXIMUM_PALETTE_ENTRIES`] times
    /// [`MAXIMUM_PALETTE_WEIGHT`], so it cannot overflow.
    pub fn total_weight(&self) -> u32 {
        self.entries.values().sum()
    }
}

/// Most stamps one catalog may name.
pub const MAXIMUM_STAMPS: usize = 32;
/// Most bytes of a stamp name.
pub const MAXIMUM_STAMP_NAME_BYTES: usize = 64;
/// Most objects one stamp holds: the engine's limit for one
/// `place_objects` edit (ADR 0009).
pub const MAXIMUM_STAMP_MEMBERS: usize = 64;
/// The largest offset of a stamp object from the stamp's anchor tile, on
/// either axis and either way: the engine's bound for `place_objects`
/// (ADR 0009). A quarter turn or a mirror keeps an offset inside it.
pub const MAXIMUM_STAMP_MEMBER_OFFSET: i64 = 4_095;

/// Most object scatters one catalog may name.
pub const MAXIMUM_SCATTERS: usize = 32;
/// Most bytes of an object scatter's name.
pub const MAXIMUM_SCATTER_NAME_BYTES: usize = 64;
/// Most entries (kinds of object) one object scatter holds.
pub const MAXIMUM_SCATTER_ENTRIES: usize = 32;
/// The largest weight of one entry; the smallest is 1.
pub const MAXIMUM_SCATTER_WEIGHT: u32 = 10_000;
/// The largest density of an object scatter: every tile. The smallest is 1.
pub const MAXIMUM_SCATTER_DENSITY: u16 = 1_000;
/// The largest distance of an object scatter, in tiles; the smallest is 1.
pub const MAXIMUM_SCATTER_DISTANCE: u16 = 16;
/// Most ground values an object scatter names.
pub const MAXIMUM_SCATTER_GROUND: usize = 256;

/// What the object scatter brush places (`decisions/0026-scatter-objects.md`):
/// an `editing.scatters` entry, and the settings every `scatter_objects`
/// edit records.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ObjectScatter {
    /// The kinds of object, 1 to [`MAXIMUM_SCATTER_ENTRIES`], each drawn as
    /// often as its weight says. Their order is part of the draw.
    pub entries: Vec<ScatterEntry>,
    /// How many of a thousand tiles are drawn, from 1 to
    /// [`MAXIMUM_SCATTER_DENSITY`], before the distance thins them out.
    pub density: u16,
    /// The least distance between two objects of the entries' prototypes, in
    /// tiles, from 1 to [`MAXIMUM_SCATTER_DISTANCE`].
    pub distance: u16,
    /// The ground the objects may stand on; `None` for any ground.
    pub ground: Option<ScatterGround>,
}

/// One kind of object an [`ObjectScatter`] places.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScatterEntry {
    /// A prototype `editing.objects` grants.
    pub proto: String,
    /// Its mix or its one variant; `None` for its mix `default`, or for a
    /// prototype without variants.
    pub look: Option<VariantChoice>,
    /// From 1 to [`MAXIMUM_SCATTER_WEIGHT`].
    pub weight: u32,
}

/// The ground an [`ObjectScatter`] may stand on: tiles that hold one of
/// `values` on ground grid `grid`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScatterGround {
    pub grid: String,
    /// 1 to [`MAXIMUM_SCATTER_GROUND`], distinct and in increasing order.
    pub values: Vec<String>,
}

/// Most road styles one catalog may name.
pub const MAXIMUM_ROAD_STYLES: usize = 32;
/// Most bytes of a road style name.
pub const MAXIMUM_ROAD_STYLE_NAME_BYTES: usize = 64;
/// The largest road style radius: the engine's corridor radius bound (the
/// brush's own, 8; `tilewright_editor_ui::corridor::MAXIMUM_RADIUS`).
pub const MAXIMUM_ROAD_RADIUS: u16 = 8;
/// The widest bank band of a road style, in tiles beyond the centre.
pub const MAXIMUM_ROAD_BANK_WIDTH: u16 = 4;
/// The deepest carve of a road style: the whole span of heights a catalog
/// may grant, from `-MAXIMUM_HEIGHT` to `MAXIMUM_HEIGHT`.
pub const MAXIMUM_ROAD_CARVE_DEPTH: i32 = 2 * MAXIMUM_HEIGHT;

/// What a road style paints a band with: one terrain value, or a scatter
/// palette of `editing.palettes` drawn per cell from the road's seed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RoadPaint {
    /// `{"value": proto}`: a value `editing.terrain` grants on the
    /// style's grid.
    Value(String),
    /// `{"palette": name}`: an `editing.palettes` entry on the style's
    /// grid, named, as a scatter step names it.
    Palette(String),
}

/// A road style's optional bank: a band `width` tiles wide on both sides
/// of the centre.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoadBank {
    pub paint: RoadPaint,
    /// From 1 to [`MAXIMUM_ROAD_BANK_WIDTH`].
    pub width: u16,
}

/// What a road style does to the heights of its centre.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RoadHeights {
    /// `"none"`, or the member left out: heights are not touched.
    #[default]
    None,
    /// `"grade"`: an even slope between the heights recorded at
    /// consecutive points.
    Grade,
    /// `{"carve": depth}`: the heights a road records are its bed, graded
    /// as for `Grade`, and a cell is lowered to the bed only where it is
    /// above it; never raised. `depth`, from 1 to
    /// [`MAXIMUM_ROAD_CARVE_DEPTH`], tells a client how far below the
    /// ground to put a new bed; the engine does not use it.
    Carve(i32),
}

/// The sides masks a road style's wall table maps, each to a prototype:
/// every mask from 1 to 15, the sum of the sides a piece joins (north 1,
/// east 2, south 4, west 8; `decisions/0020-road-walls.md`). Mask 0, a
/// piece that joins nothing, is never placed: a road's wall is a
/// 4-connected path of at least two tiles, so every piece joins one.
pub const ROAD_WALL_MASKS: std::ops::RangeInclusive<u8> = 1..=15;

/// A road style's optional wall: the prototype placed for each sides mask
/// ([`ROAD_WALL_MASKS`], all of them), every one granted by
/// `editing.objects`, which also gives the render layer of a placed piece.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoadWalls {
    /// One prototype per mask, keyed by mask, from 1 to 15.
    pub pieces: BTreeMap<u8, String>,
}

impl RoadWalls {
    /// Whether `proto` is one of the wall's pieces.
    pub fn holds(&self, proto: &str) -> bool {
        self.pieces.values().any(|piece| piece == proto)
    }
}

/// One `editing.road_styles` entry (`decisions/0019-draw-road.md`): what a
/// `draw_road` edit paints on ground grid `grid` and does to the heights.
/// Every value is granted on `grid`, every palette is one of the catalog's
/// on `grid`, and a style with heights needs `editing.heights`, so a style
/// the catalog loads can always be drawn in the view.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoadStyle {
    pub grid: String,
    pub center: RoadPaint,
    /// The default corridor radius around the line, 0 to
    /// [`MAXIMUM_ROAD_RADIUS`]; a road may record another.
    pub radius: u16,
    pub bank: Option<RoadBank>,
    pub heights: RoadHeights,
    /// Optional `walls`: wall pieces placed along the road's line
    /// (`decisions/0020-road-walls.md`).
    pub walls: Option<RoadWalls>,
}

/// One `editing.stamps` entry: objects placed together, each a prototype
/// `editing.objects` grants at an offset from the tile the stamp is put
/// down on.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Stamp {
    /// The objects in catalog order, which is the order they are placed
    /// and stacked in. From 1 to [`MAXIMUM_STAMP_MEMBERS`]; two may share
    /// a tile, and the same prototype and offset may repeat.
    pub objects: Vec<StampMember>,
}

/// One object of a [`Stamp`]: a prototype, its offset `[dx, dy]` in plane
/// tiles from the anchor tile, as the catalog lists it (before any turn or
/// mirror the desktop applies), and its look, `None` for the mix `default`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StampMember {
    pub proto: String,
    pub offset: [i64; 2],
    pub look: Option<VariantChoice>,
}

/// `editing.anchors`: a capability flag, never a list of anchor ids, so the
/// catalog keeps loading when anchors are added, moved or deleted.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AnchorGrant {
    /// Edit the anchors of the active view's plane: create one on a tile of
    /// the active view, move one that is on a tile of the view to another,
    /// and delete any one of the plane that no portal names, wherever it
    /// is. Anchor ids are fixed once created.
    pub edit: bool,
}

/// `editing.zones`: capability flags, never a list of zone ids, so the
/// catalog keeps loading when zones are added, renamed or deleted.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ZoneGrant {
    /// Paint the zone of tiles in the active view (the zone brush).
    pub paint: bool,
    /// Manage the zone definitions of the active view's plane: edit a
    /// zone's display name and parent, create a zone, and delete an unused
    /// one. Zone ids are fixed once created.
    pub manage: bool,
}

/// One `editing.objects` entry, keyed by its prototype.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ObjectGrant {
    pub layer: String,
    pub fields: BTreeSet<String>,
    /// Optional `defaults`: field values written into a newly placed object
    /// of this prototype, as `(name, canonical JSON)` in catalog order. The
    /// names are profile object fields; World validates the values again
    /// when the placement is prepared.
    pub defaults: Vec<(String, String)>,
    /// Optional `portal`: set, change or clear the portal of a top-level
    /// object of this prototype in the active view. The target may be
    /// anywhere; World checks that its plane and anchor exist.
    pub portal: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ResourceSpec {
    pub path: String,
    pub digest: [u8; 32],
    pub width: u32,
    pub height: u32,
    /// Whether the resource's `license` is `project` (catalog format 2
    /// only): art the world's project supplies under its own license.
    pub project: bool,
}

/// The first catalog format: every resource's `license` is `MIT`.
pub const FORMAT_1: &str = "tilewright.editor-preview/1";
/// The second catalog format: format 1 with one change, a resource's
/// `license` may also be `project`. An editor that knows only format 1
/// refuses it.
pub const FORMAT_2: &str = "tilewright.editor-preview/2";

#[derive(Clone, Debug)]
pub struct PreviewCatalog {
    pub(crate) revision: [u8; 32],
    pub(crate) format: &'static str,
    pub(crate) profile: (String, String),
    pub(crate) plane: String,
    pub(crate) layer: i32,
    pub(crate) bounds: [i64; 4],
    /// The catalog's own `view.bounds`, where every view window is placed
    /// from ([`crate::follow_camera`]).
    pub(crate) home: [i64; 4],
    pub(crate) presentation: String,
    pub(crate) resources: BTreeMap<String, ResourceSpec>,
    pub(crate) prototypes: BTreeMap<String, PrototypeEntry>,
    pub(crate) editing: EditingCapabilities,
    /// The longest period of the catalog's animations (ADR 0023), worked
    /// out once at load: `None` when none changes frame.
    pub(crate) longest: Option<u64>,
}

/// The largest side of a catalog `footprint`, in tiles.
pub const MAXIMUM_FOOTPRINT: u16 = 64;
/// The largest catalog `scale`, the renderer's bound.
pub const MAXIMUM_SCALE: f64 = 16.0;
/// The smallest catalog `scale`, 1/64.
pub const MINIMUM_SCALE: f64 = 1.0 / 64.0;
/// The renderer's largest quad span, in screen pixels: a quad must stay
/// one pixel below the scene's largest side (render-world `SPAN_MARGIN_PX`).
pub(crate) fn maximum_span(limits: PreviewLimits) -> f64 {
    f64::from(limits.scene.maximum_dimension) - 1.0
}

/// A catalog prototype entry: the resource it draws with, its anchor and
/// where its art sits (ADR 0021).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PrototypeEntry {
    pub resource: String,
    pub anchor: Anchor,
    pub placement: Placement,
    /// The optional `facing` member (ADR 0022).
    pub facing: Option<Facing>,
    /// The optional `variants` member (ADR 0025).
    pub variants: Option<VariantArt>,
    /// The optional `animation` member (ADR 0023): objects of the
    /// prototype draw it in place of `resource`, which stays the still the
    /// palette and the terrain ghosts show.
    pub animation: Option<CatalogAnimation>,
}

impl PrototypeEntry {
    /// The entry's animation, its facing values' (ADR 0023) and its
    /// variants' (ADR 0025).
    pub(crate) fn animations(&self) -> impl Iterator<Item = &CatalogAnimation> {
        let facings = self.facing.iter().flat_map(|f| f.animations.values());
        let variants = self.variants.iter().flat_map(|v| v.animations.values());
        self.animation.iter().chain(facings).chain(variants)
    }
    /// The still that shows variant `variant` in a palette: its own still
    /// art, or else the entry's.
    pub(crate) fn still_of(&self, variant: Option<&str>) -> &String {
        variant
            .and_then(|variant| self.variants.as_ref()?.resources.get(variant))
            .unwrap_or(&self.resource)
    }
    /// The still art the entry can draw: its own `resource`, each facing's
    /// (ADR 0022) and each variant's (ADR 0025).
    pub(crate) fn stills(&self) -> impl Iterator<Item = &String> {
        let facings = self.facing.iter().flat_map(|f| f.resources.values());
        let variants = self.variants.iter().flat_map(|v| v.resources.values());
        std::iter::once(&self.resource)
            .chain(facings)
            .chain(variants)
    }
}

/// What draws an animation of a prototype's entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimationOf<'a> {
    /// The entry itself.
    Entry,
    /// This value of its `facing` member (ADR 0022).
    Facing(&'a str),
    /// This variant of its `variants` member (ADR 0025).
    Variant(&'a str),
}

/// Most values a `facing` member maps or orders.
pub const MAXIMUM_FACINGS: usize = 64;

/// A prototype's optional `facing` member (ADR 0022): which profile object
/// field holds an object's facing, the art each value draws with, and
/// optionally the values in clockwise order. The art shares the entry's
/// anchor, pivot, scale and footprint; a value without art, or an object
/// without the field, draws with the entry's own `resource`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facing {
    /// A profile object field of type `string` with `values`.
    pub field: String,
    /// Each value mapped to one resource, with the resource id it draws
    /// with, in byte order.
    pub resources: BTreeMap<String, String>,
    /// Each value mapped to an animation (ADR 0023), in byte order; no
    /// value is in both maps.
    pub animations: BTreeMap<String, CatalogAnimation>,
    /// The values in clockwise order: 4 or 8 values evenly spaced around a
    /// full turn, or 2 values forming an axis pair (90° apart); other counts
    /// never turn with the view. Empty when the entry leaves `order` out.
    pub order: Vec<String>,
    /// The looks (ADR 0025) that give an object a facing of their own: a
    /// variant of the World's prototype that sets `field`, or a mix with one.
    looks: Vec<VariantChoice>,
}

impl Facing {
    /// Whether an object with `look` (`None` is its mix `default`) has, or on
    /// some tiles has, its facing from its variant while it sets none itself.
    pub fn from_look(&self, look: Option<&VariantChoice>) -> bool {
        match look {
            Some(look) => self.looks.contains(look),
            None => self
                .looks
                .contains(&VariantChoice::Mix(DEFAULT_MIX.to_owned())),
        }
    }
    /// Whether facings turn with the view: `order` lists 2, 4 or 8 values.
    /// With 4 or 8 a quarter turn of the view is a whole number of steps;
    /// 2 values are an axis pair (such as `ns` and `ew`, 90° apart) that
    /// swaps on every quarter turn (owner decision, 2026-12-14).
    pub fn turns_with_view(&self) -> bool {
        matches!(self.order.len(), 2 | 4 | 8)
    }
    /// The value whose art an object facing `value` draws with in a view
    /// turned `rotation` quarter turns clockwise: `value` itself unless
    /// facings turn with the view and `value` is in `order`, else the value
    /// `rotation × order.len() / 4` steps clockwise of it (4 or 8 values),
    /// or `rotation` steps (2 values: an axis pair swaps on every quarter
    /// turn). The view turns
    /// the World clockwise on screen, so an object seen from the new side
    /// shows the art of the facing that much further clockwise.
    pub fn shown<'a>(&'a self, value: &'a str, rotation: u8) -> &'a str {
        if !self.turns_with_view() {
            return value;
        }
        let Some(index) = self.order.iter().position(|v| v == value) else {
            return value;
        };
        let count = self.order.len();
        let turns = usize::from(rotation % 4);
        let steps = if count == 2 { turns } else { turns * count / 4 };
        &self.order[(index + steps) % count]
    }
    /// The values Place mode steps through, clockwise: `order` when the
    /// entry gives one, else the mapped values in byte order.
    pub fn cycle(&self) -> Vec<&str> {
        if self.order.is_empty() {
            self.mapped()
        } else {
            self.order.iter().map(String::as_str).collect()
        }
    }
    /// The value after `value` in [`Self::cycle`], wrapping; the first
    /// value when `value` is not in it.
    pub fn next(&self, value: Option<&str>) -> String {
        let cycle = self.cycle();
        let at = value.and_then(|value| cycle.iter().position(|v| *v == value));
        let index = at.map_or(0, |at| (at + 1) % cycle.len());
        cycle[index].to_owned()
    }
    /// Whether a placement may write `value`. Place writes only values the
    /// member names (in `order` or mapped); other field values need a field
    /// edit.
    pub fn offers(&self, value: &str) -> bool {
        self.has_art(value) || self.order.iter().any(|v| v == value)
    }
    /// Whether `value` is mapped to art: a resource or an animation.
    pub fn has_art(&self, value: &str) -> bool {
        self.resources.contains_key(value) || self.animations.contains_key(value)
    }
    /// The mapped values in byte order, still or animated.
    pub fn mapped(&self) -> Vec<&str> {
        let mut values: Vec<&str> = self
            .resources
            .keys()
            .chain(self.animations.keys())
            .map(String::as_str)
            .collect();
        values.sort_unstable();
        values
    }
    /// The values of a view-turning `order` without art: an object turned
    /// onto one draws the default art (lint's `catalog.facing_unmapped`).
    pub fn unmapped_in_order(&self) -> Vec<&str> {
        if !self.turns_with_view() {
            return Vec::new();
        }
        self.order
            .iter()
            .filter(|value| !self.has_art(value))
            .map(String::as_str)
            .collect()
    }
}

/// A prototype's optional `variants` member (ADR 0025): the art each of the
/// prototype's World variants draws with. The art shares the entry's
/// anchor, pivot, scale and footprint; a variant without art draws with the
/// entry's own `resource`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VariantArt {
    /// Each variant mapped to one resource, with the resource id it draws
    /// with, in byte order.
    pub resources: BTreeMap<String, String>,
    /// Each variant mapped to an animation (ADR 0023), in byte order; no
    /// variant is in both maps.
    pub animations: BTreeMap<String, CatalogAnimation>,
}

impl VariantArt {
    /// Whether `variant` is mapped to art: a resource or an animation.
    pub fn has_art(&self, variant: &str) -> bool {
        self.resources.contains_key(variant) || self.animations.contains_key(variant)
    }
    /// The mapped variants in byte order, still or animated.
    pub fn mapped(&self) -> Vec<&str> {
        let mut variants: Vec<&str> = self
            .resources
            .keys()
            .chain(self.animations.keys())
            .map(String::as_str)
            .collect();
        variants.sort_unstable();
        variants
    }
}

/// A prototype's optional placement members (ADR 0021). Each is `None`
/// when the entry leaves it out; the preview then uses the default.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placement {
    /// The foot point in image pixels, from the art's top left corner.
    /// The default is the bottom centre, `[width / 2, height]`.
    pub pivot: Option<[f64; 2]>,
    /// A uniform scale, from [`MINIMUM_SCALE`] to [`MAXIMUM_SCALE`]. The default
    /// is 1.
    pub scale: Option<f64>,
    /// The tiles covered along x and y, each 1 to [`MAXIMUM_FOOTPRINT`],
    /// from the head tile (the minimum corner). The default is 1 × 1.
    pub footprint: Option<[u16; 2]>,
}

impl Placement {
    /// The footprint, 1 × 1 by default.
    pub fn tiles(&self) -> [u16; 2] {
        self.footprint.unwrap_or([1, 1])
    }
    /// The renderer's `offset_px` and `scale` for art of `width` by
    /// `height` pixels. The renderer puts the art's bottom centre on the
    /// foot and scales about it, and does not scale `offset_px`; so the
    /// pivot `[px, py]` at scale `s` is the offset
    /// `[(width / 2 - px) * s, (height - py) * s]`.
    pub fn offset_and_scale(&self, width: u32, height: u32) -> ([f32; 2], [f32; 2]) {
        let s = self.scale.unwrap_or(1.0);
        #[allow(clippy::cast_possible_truncation)]
        let offset = self.pivot.map_or([0.0, 0.0], |[px, py]| {
            [
                ((f64::from(width) / 2.0 - px) * s) as f32,
                ((f64::from(height) - py) * s) as f32,
            ]
        });
        #[allow(clippy::cast_possible_truncation)]
        let scale = s as f32;
        (offset, [scale, scale])
    }
}

impl PreviewCatalog {
    pub const fn revision(&self) -> [u8; 32] {
        self.revision
    }
    pub fn profile(&self) -> (&str, &str) {
        (&self.profile.0, &self.profile.1)
    }
    pub fn view(&self) -> (&str, i32, [i64; 4]) {
        (&self.plane, self.layer, self.bounds)
    }
    /// The catalog's own `view.bounds`, where a session starts and every
    /// view window is placed from.
    pub const fn home_bounds(&self) -> [i64; 4] {
        self.home
    }
    /// Whether the active view may be edited: it lies inside the catalog's
    /// edit area (`editing.area`, by default the catalog's own view). The
    /// desktop and the sandbox read this one rule; outside the area the
    /// desktop's moving view window only shows the world.
    pub fn editable(&self) -> bool {
        match self.editing.area {
            EditArea::View => self.bounds == self.home,
            EditArea::Plane => true,
            EditArea::Bounds(area) => contains(area, self.bounds),
        }
    }
    /// This catalog with its active view moved to `bounds` on the same
    /// plane and layer: the moving view window. Everything else, the
    /// revision included, is the catalog's, so the files it was loaded from
    /// still verify it; only the view's scope moves.
    ///
    /// # Errors
    /// When `bounds` is empty, overflows or holds more than
    /// `limits.maximum_cells` cells.
    pub fn with_view_bounds(
        &self,
        bounds: [i64; 4],
        limits: PreviewLimits,
    ) -> Result<Self, PreviewError> {
        crate::validate_bounds(bounds, limits)?;
        Ok(Self {
            bounds,
            ..self.clone()
        })
    }
    pub fn presentation(&self) -> &str {
        &self.presentation
    }
    pub const fn editing(&self) -> &EditingCapabilities {
        &self.editing
    }
    /// The catalog's prototypes in id order: each with the id of the
    /// resource it is drawn with and its anchor, `ground` or `standing`.
    pub fn prototypes(&self) -> impl Iterator<Item = (&str, &str, &'static str)> {
        self.prototypes.iter().map(|(proto, entry)| {
            (
                proto.as_str(),
                entry.resource.as_str(),
                match entry.anchor {
                    Anchor::Ground => "ground",
                    Anchor::Standing => "standing",
                },
            )
        })
    }
    /// The placement members `proto`'s entry gives, `None` when the
    /// catalog does not map it.
    pub fn placement(&self, proto: &str) -> Option<Placement> {
        self.prototypes.get(proto).map(|entry| entry.placement)
    }
    /// The `facing` member `proto`'s entry gives (ADR 0022), `None` when
    /// it has none or the catalog does not map `proto`.
    pub fn facing(&self, proto: &str) -> Option<&Facing> {
        self.prototypes.get(proto)?.facing.as_ref()
    }
    /// Whether any prototype entry sets a `facing`.
    pub fn sets_facings(&self) -> bool {
        self.prototypes.values().any(|entry| entry.facing.is_some())
    }
    /// The `variants` member `proto`'s entry gives (ADR 0025), `None` when
    /// it has none or the catalog does not map `proto`.
    pub fn variant_art(&self, proto: &str) -> Option<&VariantArt> {
        self.prototypes.get(proto)?.variants.as_ref()
    }
    /// Each standing prototype with the largest side its art is drawn at,
    /// in screen pixels at zoom 1: the resource's larger side times the
    /// entry's scale.
    /// Still and animated facings (ADR 0022) and variants (ADR 0025) count,
    /// and an animation counts its largest frame (ADR 0023).
    pub fn standing_sides(&self) -> impl Iterator<Item = (&str, f64)> {
        self.prototypes.iter().filter_map(|(proto, entry)| {
            let stills = entry
                .stills()
                .filter_map(|resource| self.resources.get(resource))
                .map(|spec| (spec.width, spec.height));
            let frames = entry
                .animations()
                .flat_map(|animation| animation.sizes(&self.resources));
            let side = stills
                .chain(frames)
                .map(|(width, height)| width.max(height))
                .max()
                .unwrap_or(1);
            (entry.anchor == Anchor::Standing).then(|| {
                (
                    proto.as_str(),
                    f64::from(side) * entry.placement.scale.unwrap_or(1.0),
                )
            })
        })
    }
    /// The `animation` member `proto`'s entry gives (ADR 0023), `None`
    /// when it has none or the catalog does not map `proto`.
    pub fn animation(&self, proto: &str) -> Option<&CatalogAnimation> {
        self.prototypes.get(proto)?.animation.as_ref()
    }
    /// Whether any entry, facing value or variant has an animation
    /// that changes frame: the desktop then offers its playback rows.
    pub const fn animates(&self) -> bool {
        self.longest.is_some()
    }
    /// The longest period of the catalog's animations, in milliseconds,
    /// `None` when none changes frame: the span of the desktop's scrub row.
    pub const fn longest_period(&self) -> Option<u64> {
        self.longest
    }
    /// Each prototype with an animation, its own, a facing value's or a
    /// variant's, in id order: the prototype, whose it is and the animation.
    pub fn animations(&self) -> impl Iterator<Item = (&str, AnimationOf<'_>, &CatalogAnimation)> {
        self.prototypes.iter().flat_map(|(proto, entry)| {
            let own = entry
                .animation
                .iter()
                .map(move |animation| (proto.as_str(), AnimationOf::Entry, animation));
            let faced = entry.facing.iter().flat_map(move |facing| {
                facing.animations.iter().map(move |(value, animation)| {
                    (proto.as_str(), AnimationOf::Facing(value), animation)
                })
            });
            let varied = entry.variants.iter().flat_map(move |variants| {
                variants.animations.iter().map(move |(id, animation)| {
                    (proto.as_str(), AnimationOf::Variant(id), animation)
                })
            });
            own.chain(faced).chain(varied)
        })
    }
    /// The renderer's largest quad span under `limits`, in screen pixels.
    pub fn maximum_span(limits: PreviewLimits) -> f64 {
        maximum_span(limits)
    }
    /// Whether any prototype entry sets a `footprint`.
    pub fn sets_footprints(&self) -> bool {
        self.prototypes
            .values()
            .any(|entry| entry.placement.footprint.is_some())
    }
    /// The catalog path of resource `id`, `None` when it declares none.
    pub fn resource_path(&self, id: &str) -> Option<&str> {
        self.resources.get(id).map(|spec| spec.path.as_str())
    }
    /// How many resources the catalog declares.
    pub fn resource_count(&self) -> usize {
        self.resources.len()
    }
    /// The catalog's format: [`FORMAT_1`] or [`FORMAT_2`].
    pub const fn format(&self) -> &'static str {
        self.format
    }
    /// How many of the catalog's resources have the license `project`:
    /// art the project supplies under its own license. Every resource
    /// counts, drawn in the current view or not.
    pub fn project_art_resources(&self) -> usize {
        self.resources.values().filter(|spec| spec.project).count()
    }
    /// Whether project art is loaded: at least one resource has the
    /// license `project`. Every image the editor makes of a world while
    /// its catalog contains project art is marked (see [`crate::mark`]).
    pub fn contains_project_art(&self) -> bool {
        self.project_art_resources() > 0
    }
    /// Whether `uid` names a top-level object in this view's plane and
    /// spatial layer whose tile lies inside the view bounds. Per-prototype
    /// grants reach only such objects; per-uid grants keep their own reach.
    pub fn in_active_view(&self, world: &World, uid: &str) -> bool {
        placed_tile(world, uid)
            .is_some_and(|(plane, layer, [x, y])| self.tile_in_active_view(plane, layer, x, y))
    }
    /// Whether plane tile `x, y` of spatial `layer` in `plane` is inside the
    /// active view: the catalog's plane and spatial layer, with the tile in
    /// the half-open view bounds. Placement uses the same scope as the
    /// per-prototype grants of [`Self::in_active_view`].
    pub fn tile_in_active_view(&self, plane: &str, layer: i32, x: i64, y: i64) -> bool {
        let [min_x, min_y, width, height] = self.bounds;
        plane == self.plane
            && layer == self.layer
            && x.checked_sub(min_x).is_some_and(|x| x >= 0 && x < width)
            && y.checked_sub(min_y).is_some_and(|y| y >= 0 && y < height)
    }
    /// The `editing.objects` grant for `uid`'s prototype, when the object
    /// is in the active view.
    fn prototype_grant(&self, world: &World, uid: &str) -> Option<&ObjectGrant> {
        let grant = self.editing.objects.get(&world.object(uid)?.proto)?;
        self.in_active_view(world, uid).then_some(grant)
    }
    /// Movement is granted per uid (`movable_uids`) or, in the active view,
    /// per prototype.
    pub fn can_move(&self, world: &World, uid: &str) -> bool {
        self.editing.movable_uids.contains(uid) || self.prototype_grant(world, uid).is_some()
    }
    /// A field edit is granted per uid (`fields`) or, in the active view,
    /// per prototype.
    pub fn can_edit_field(&self, world: &World, uid: &str, field: &str) -> bool {
        self.editing
            .fields
            .iter()
            .any(|(object, name)| object == uid && name == field)
            || self
                .prototype_grant(world, uid)
                .is_some_and(|grant| grant.fields.contains(field))
    }
    /// Deletion is granted only per prototype, in the active view.
    pub fn can_delete(&self, world: &World, uid: &str) -> bool {
        self.prototype_grant(world, uid).is_some()
    }
    /// Portal editing is granted only per prototype (`portal: true`), in
    /// the active view.
    pub fn can_edit_portal(&self, world: &World, uid: &str) -> bool {
        self.prototype_grant(world, uid)
            .is_some_and(|grant| grant.portal)
    }
    /// Every field name granted for `uid`, per uid then per prototype,
    /// without duplicates.
    pub fn editable_fields(&self, world: &World, uid: &str) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .editing
            .fields
            .iter()
            .filter(|(object, _)| object == uid)
            .map(|(_, field)| field.as_str())
            .collect();
        if let Some(grant) = self.prototype_grant(world, uid) {
            for field in &grant.fields {
                if !names.contains(&field.as_str()) {
                    names.push(field);
                }
            }
        }
        names
    }
    #[allow(clippy::cast_precision_loss)]
    pub fn default_view(
        &self,
        world: &World,
        width: u32,
        height: u32,
        generation: u64,
    ) -> ViewSpec {
        ViewSpec {
            plane: self.plane.clone(),
            layer: self.layer,
            bounds: self.bounds,
            camera: Camera {
                projection: projection(world),
                center: [
                    self.bounds[0] as f64 + self.bounds[2] as f64 / 2.0,
                    self.bounds[1] as f64 + self.bounds[3] as f64 / 2.0,
                ],
                zoom: 1.0,
                width,
                height,
                sampling: tilewright_scene::Sampling::Nearest,
            },
            frame_revision: generation,
            grid: self
                .editing
                .terrain
                .keys()
                .next()
                .cloned()
                .or_else(|| world.profile().ground_layers.first().cloned()),
            hidden_layers: std::collections::BTreeSet::new(),
            rotation: 0,
            clock_millis: 0,
        }
    }
}

/// Where top-level object `uid` stands: its plane, spatial layer and head
/// tile in plane coordinates. `None` for a carried object, one without a
/// position, or coordinates past the `i64` range.
pub fn placed_tile<'a>(world: &'a World, uid: &str) -> Option<(&'a str, i32, [i64; 2])> {
    let location = world.object_location(uid)?;
    let [x, y] = world.object(uid)?.at?;
    let (plane_id, plane) = world.planes().get_key_value(&location.plane)?;
    if location.path.len() != 1 {
        return None;
    }
    let size = i64::from(plane.chunk_size);
    let global = |chunk: i64, local: u16| chunk.checked_mul(size)?.checked_add(i64::from(local));
    Some((
        plane_id.as_str(),
        location.chunk.0,
        [global(location.chunk.1, x)?, global(location.chunk.2, y)?],
    ))
}

pub(crate) fn projection(world: &World) -> Projection {
    match world.profile().projection {
        tilewright_source::Projection::Isometric {
            tile_width,
            tile_height,
        } => Projection::Isometric {
            tile_width,
            tile_height,
        },
        tilewright_source::Projection::TopDown { tile_size, .. } => {
            Projection::TopDown { tile_size }
        }
    }
}

/// `editing.area`: `"plane"`, or a rectangle `[x, y, width, height]` that
/// holds the catalog's view `bounds` and lies on the view window grid.
fn edit_area(value: &Value, bounds: [i64; 4]) -> Result<EditArea, PreviewError> {
    if let Some(text) = value.as_str() {
        return if text == "plane" {
            Ok(EditArea::Plane)
        } else {
            Err(failure("editing.area is \"plane\" or a rectangle"))
        };
    }
    let area: [i64; 4] = array(value)?
        .iter()
        .map(integer)
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| failure("editing.area needs four integers"))?;
    if area[2] <= 0
        || area[3] <= 0
        || area[0].checked_add(area[2]).is_none()
        || area[1].checked_add(area[3]).is_none()
        || !contains(area, bounds)
    {
        return Err(failure(
            "editing.area must be a rectangle holding the view's bounds",
        ));
    }
    // On the window grid: every window is wholly inside or wholly outside,
    // so no part of the area is one no window can edit.
    let aligned = (0..2).all(|axis| {
        bounds[axis]
            .checked_sub(area[axis])
            .is_some_and(|offset| offset % bounds[axis + 2] == 0)
            && area[axis + 2] % bounds[axis + 2] == 0
    });
    if !aligned {
        return Err(failure(format!(
            "editing.area must lie on the view window grid: its corner a whole number of views ({} x {} tiles) from the view's and its size whole views",
            bounds[2], bounds[3]
        )));
    }
    Ok(EditArea::Bounds(area))
}

/// Whether rectangle `outer` holds rectangle `inner` (both checked).
fn contains(outer: [i64; 4], inner: [i64; 4]) -> bool {
    inner[0] >= outer[0]
        && inner[1] >= outer[1]
        && inner[0] + inner[2] <= outer[0] + outer[2]
        && inner[1] + inner[3] <= outer[1] + outer[3]
}

fn closed(value: &Value, keys: &[&str]) -> Result<(), PreviewError> {
    let members = value
        .as_object()
        .ok_or_else(|| failure("expected object"))?;
    if members.len() != keys.len()
        || members
            .iter()
            .any(|member| !keys.contains(&member.key.as_str()))
    {
        return Err(failure("unknown or missing catalog key"));
    }
    Ok(())
}
/// Like [`closed`], but the `optional` keys may also appear.
fn closed_optional(value: &Value, keys: &[&str], optional: &[&str]) -> Result<(), PreviewError> {
    let members = value
        .as_object()
        .ok_or_else(|| failure("expected object"))?;
    let present = members
        .iter()
        .filter(|member| keys.contains(&member.key.as_str()))
        .count();
    if present != keys.len()
        || members.iter().any(|member| {
            !keys.contains(&member.key.as_str()) && !optional.contains(&member.key.as_str())
        })
    {
        return Err(failure("unknown or missing catalog key"));
    }
    Ok(())
}
fn member<'a>(value: &'a Value, key: &str) -> Result<&'a Value, PreviewError> {
    value
        .get(key)
        .ok_or_else(|| failure(format!("missing {key}")))
}
fn string(value: &Value) -> Result<String, PreviewError> {
    value
        .as_str()
        .filter(|v| !v.is_empty() && v.len() <= 1024 && !v.chars().any(char::is_control))
        .map(str::to_owned)
        .ok_or_else(|| failure("expected bounded nonempty string"))
}
fn identifier(value: &Value) -> Result<String, PreviewError> {
    let s = string(value)?;
    if !tilewright_source::is_identifier(&s) {
        return Err(failure("invalid identifier"));
    }
    Ok(s)
}
fn array(value: &Value) -> Result<&[Value], PreviewError> {
    value.as_array().ok_or_else(|| failure("expected array"))
}
fn integer(value: &Value) -> Result<i64, PreviewError> {
    value.as_i64().ok_or_else(|| failure("expected integer"))
}
fn dimension(value: &Value, limits: PreviewLimits) -> Result<u32, PreviewError> {
    u32::try_from(integer(value)?)
        .ok()
        .filter(|v| *v > 0 && *v <= limits.scene.maximum_dimension)
        .ok_or_else(|| failure("invalid resource dimensions"))
}
// The v1 catalog deliberately requires this exact lowercase portable suffix.
#[allow(clippy::case_sensitive_file_extension_comparisons)]
pub(crate) fn portable_path(s: &str) -> bool {
    s.starts_with("preview-assets/")
        && s.ends_with(".atx1")
        && s.len() <= 512
        && !s.contains(['\\', ':', '\0'])
        && s.split('/').all(|p| {
            !p.is_empty()
                && p != "."
                && p != ".."
                && !p.ends_with(['.', ' '])
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
}
fn digest(value: &Value) -> Result<[u8; 32], PreviewError> {
    let s = string(value)?;
    if s.len() != 64
        || !s
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(failure("expected lowercase SHA-256"));
    }
    let mut out = [0; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte =
            u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| failure("invalid digest"))?;
    }
    if out == [0; 32] {
        return Err(failure("zero resource digest"));
    }
    Ok(out)
}

/// The JSONC bounds a catalog is parsed under: the catalog's own limits,
/// and lines bounded only by its bytes, so a compact one-line catalog and a
/// pretty-printed one are taken alike.
pub fn catalog_parse_limits(limits: PreviewLimits) -> tilewright_jsonc::Limits {
    tilewright_jsonc::Limits {
        max_input_bytes: limits.maximum_catalog_bytes,
        max_values: limits.maximum_catalog_values,
        max_array_items: limits.maximum_entries,
        max_lines: limits.maximum_catalog_bytes,
        max_line_bytes: limits.maximum_catalog_bytes,
        ..tilewright_jsonc::Limits::default()
    }
}

pub(crate) fn decode(
    text: String,
    world: &World,
    limits: PreviewLimits,
) -> Result<PreviewCatalog, PreviewError> {
    let document = Document::parse(
        text,
        &catalog_parse_limits(limits),
    )
    .map_err(|e| {
        use tilewright_jsonc::ErrorCode;
        match e.code {
            ErrorCode::InputTooLarge
            | ErrorCode::ValueLimit
            | ErrorCode::ArrayLimit
            | ErrorCode::TooManyLines
            | ErrorCode::LineTooLong => failure(format!(
                "the catalog is over the editor's bounds ({e}): at most {} resources, prototypes or other entries in one list, {} JSON values and {} bytes",
                limits.maximum_entries, limits.maximum_catalog_values, limits.maximum_catalog_bytes
            )),
            _ => failure(e.to_string()),
        }
    })?;
    let root = document.root();
    closed(
        root,
        &[
            "format",
            "profile",
            "view",
            "presentation",
            "resources",
            "prototypes",
            "editing",
        ],
    )?;
    let format = match member(root, "format")?.as_str() {
        Some(FORMAT_1) => FORMAT_1,
        Some(FORMAT_2) => FORMAT_2,
        _ => return Err(failure("unsupported preview format")),
    };
    let p = member(root, "profile")?;
    closed(p, &["id", "version"])?;
    let profile = (
        identifier(member(p, "id")?)?,
        string(member(p, "version")?)?,
    );
    if profile.0 != world.profile().id || profile.1 != world.profile().version {
        return Err(failure("catalog profile mismatch"));
    }
    let v = member(root, "view")?;
    closed(v, &["plane", "layer", "bounds"])?;
    let plane = identifier(member(v, "plane")?)?;
    if !world.planes().contains_key(&plane) {
        return Err(failure("unknown view plane"));
    }
    let layer =
        i32::try_from(integer(member(v, "layer")?)?).map_err(|_| failure("layer overflow"))?;
    let values = array(member(v, "bounds")?)?;
    let bounds: [i64; 4] = values
        .iter()
        .map(integer)
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| failure("bounds needs four integers"))?;
    crate::validate_bounds(bounds, limits)?;
    let presentation = string(member(root, "presentation")?)?;
    if !["schematic", "authored"].contains(&presentation.as_str()) {
        return Err(failure("unknown presentation"));
    }
    let resources = resource_specs(member(root, "resources")?, limits, format == FORMAT_2)?;
    let prototypes = prototype_specs(member(root, "prototypes")?, world, &resources, limits)?;
    let mut editing = editing_specs(&document, member(root, "editing")?, world, &prototypes)?;
    if let Some(area) = member(root, "editing")?.get("area") {
        editing.area = edit_area(area, bounds)?;
    }
    let longest = prototypes
        .values()
        .flat_map(PrototypeEntry::animations)
        .filter_map(CatalogAnimation::period_millis)
        .max();
    Ok(PreviewCatalog {
        revision: crate::hash(document.source().as_bytes()),
        format,
        profile,
        plane,
        layer,
        bounds,
        home: bounds,
        presentation,
        resources,
        prototypes,
        longest,
        editing,
    })
}

/// The resources. A `license` is `MIT`, or with `project_license` (format
/// 2) also `project`; nothing else, in any case or spelling.
fn resource_specs(
    value: &Value,
    limits: PreviewLimits,
    project_license: bool,
) -> Result<BTreeMap<String, ResourceSpec>, PreviewError> {
    let mut resources = BTreeMap::new();
    let mut paths = BTreeSet::new();
    for r in array(value)? {
        closed(
            r,
            &[
                "id", "path", "sha256", "width", "height", "license", "author", "notice",
            ],
        )?;
        let id = identifier(member(r, "id")?)?;
        let path = string(member(r, "path")?)?;
        if !portable_path(&path) || !paths.insert(path.to_ascii_lowercase()) {
            return Err(failure("unsafe or duplicate resource path"));
        }
        let project = match member(r, "license")?.as_str() {
            Some("MIT") => false,
            Some("project") if project_license => true,
            _ if project_license => {
                return Err(failure("resource license must be MIT or project"));
            }
            _ => return Err(failure("resource license must be MIT")),
        };
        string(member(r, "author")?)?;
        string(member(r, "notice")?)?;
        let spec = ResourceSpec {
            path,
            digest: digest(member(r, "sha256")?)?,
            width: dimension(member(r, "width")?, limits)?,
            height: dimension(member(r, "height")?, limits)?,
            project,
        };
        if resources.insert(id, spec).is_some() {
            return Err(failure("duplicate resource ID"));
        }
    }
    Ok(resources)
}

fn prototype_specs(
    value: &Value,
    world: &World,
    resources: &BTreeMap<String, ResourceSpec>,
    limits: PreviewLimits,
) -> Result<BTreeMap<String, PrototypeEntry>, PreviewError> {
    let projection = projection(world);
    let mut prototypes = BTreeMap::new();
    for p in array(value)? {
        closed_optional(
            p,
            &["proto", "resource", "anchor"],
            &[
                "pivot",
                "scale",
                "footprint",
                "facing",
                "variants",
                "animation",
            ],
        )?;
        let proto = identifier(member(p, "proto")?)?;
        let resource = identifier(member(p, "resource")?)?;
        let anchor = match member(p, "anchor")?.as_str() {
            Some("ground") => Anchor::Ground,
            Some("standing") => Anchor::Standing,
            _ => return Err(failure("unsupported anchor")),
        };
        if !world
            .definitions()
            .contains_key(&("proto".into(), proto.clone()))
            || !resources.contains_key(&resource)
        {
            return Err(failure("unresolved prototype/resource"));
        }
        let size = resources
            .get(&resource)
            .map_or((1, 1), |spec| (spec.width, spec.height));
        let placement = placement(p, &proto, anchor, projection, size, limits)?;
        let art = (anchor, projection, placement);
        let facing = match p.get("facing") {
            None => None,
            Some(value) => {
                let facing = facing(value, &proto, world, resources, limits)?;
                let mapped = (&facing.resources, &facing.animations);
                check_mapped("facing", &proto, mapped, art, resources, limits)?;
                Some(facing)
            }
        };
        let variants = match p.get("variants") {
            None => None,
            Some(_) if facing.is_some() => {
                return Err(failure(format!(
                    "prototype {proto}: an entry has facing or variants, not both"
                )));
            }
            Some(value) => {
                let variants = variant_art(value, &proto, world, resources, limits)?;
                let mapped = (&variants.resources, &variants.animations);
                check_mapped("variant", &proto, mapped, art, resources, limits)?;
                Some(variants)
            }
        };
        let animation = match p.get("animation") {
            None => None,
            Some(value) => {
                let what = format!("prototype {proto}: animation");
                let animation = crate::animation::read(value, &what, resources, limits)?;
                check_frames(&what, &proto, &animation, art, resources, limits)?;
                Some(animation)
            }
        };
        let entry = PrototypeEntry {
            resource,
            anchor,
            placement,
            facing,
            variants,
            animation,
        };
        if prototypes.insert(proto, entry).is_some() {
            return Err(failure("duplicate prototype"));
        }
    }
    Ok(prototypes)
}

/// Refuses mapped art of a `facing` or `variants` member (`what`) that the
/// entry's placement cannot draw: each resource and each animation frame.
fn check_mapped(
    what: &str,
    proto: &str,
    (stills, animations): (
        &BTreeMap<String, String>,
        &BTreeMap<String, CatalogAnimation>,
    ),
    art: (Anchor, Projection, Placement),
    resources: &BTreeMap<String, ResourceSpec>,
    limits: PreviewLimits,
) -> Result<(), PreviewError> {
    let (anchor, projection, placement) = art;
    for resource in stills.values() {
        let size = resources
            .get(resource)
            .map_or((1, 1), |spec| (spec.width, spec.height));
        check_span(proto, anchor, projection, size, placement, limits)?;
    }
    for (key, animation) in animations {
        let what = format!("prototype {proto}: {what} {key} animation");
        check_frames(&what, proto, animation, art, resources, limits)?;
    }
    Ok(())
}

/// A prototype entry's optional `variants` member, read strictly (ADR
/// 0025): `resources`, at least one variant the World's prototype has, each
/// mapped to a catalog resource or an animation.
fn variant_art(
    value: &Value,
    proto: &str,
    world: &World,
    resources: &BTreeMap<String, ResourceSpec>,
    limits: PreviewLimits,
) -> Result<VariantArt, PreviewError> {
    let refuse = |what: &str| failure(format!("prototype {proto}: variants {what}"));
    if value.as_object().is_none() || closed_optional(value, &["resources"], &[]).is_err() {
        return Err(refuse("must be an object with resources"));
    }
    let world_variants = world
        .variants(proto)
        .ok_or_else(|| refuse("needs a prototype with variants in the World"))?
        .variants();
    // World bounds how many variants there are, and no key repeats.
    let members = member(value, "resources")?
        .as_object()
        .filter(|members| !members.is_empty())
        .ok_or_else(|| refuse("resources must map at least one variant to a resource"))?;
    let mut art = VariantArt::default();
    for item in members {
        if !world_variants.contains_key(&item.key) {
            return Err(refuse("resources keys must be variants of the prototype"));
        }
        if art.has_art(&item.key) {
            return Err(refuse("resources maps a variant twice"));
        }
        // A variant maps to one resource, or to an animation (ADR 0023).
        if item.value.as_object().is_some() {
            let what = format!("prototype {proto}: variant {} animation", item.key);
            let animation = crate::animation::read(&item.value, &what, resources, limits)?;
            art.animations.insert(item.key.clone(), animation);
            continue;
        }
        let resource = item
            .value
            .as_str()
            .filter(|id| resources.contains_key(*id))
            .ok_or_else(|| refuse("resources must name catalog resources or be animations"))?;
        art.resources.insert(item.key.clone(), resource.to_owned());
    }
    Ok(art)
}

/// The looks of `proto` whose variant, or one of whose variants, sets the
/// object field `field`. None for a required field: World wants that one on
/// the object itself, whatever its variant sets.
fn facing_looks(world: &World, proto: &str, field: &str) -> Vec<VariantChoice> {
    let spec = world.profile().object_fields.field(field);
    if spec.is_some_and(|spec| spec.required) {
        return Vec::new();
    }
    let Some(variants) = world.variants(proto) else {
        return Vec::new();
    };
    let sets = |id: &str| {
        let variant = variants.variants().get(id);
        variant.is_some_and(|variant| variant.fields.iter().any(|(name, _)| name == field))
    };
    let single = variants.variants().keys().filter(|id| sets(id));
    let mixes = variants.mixes().iter();
    single
        .map(|id| VariantChoice::Variant(id.clone()))
        .chain(
            mixes
                .filter(|(_, mix)| mix.entries().iter().any(|(id, _)| sets(id)))
                .map(|(id, _)| VariantChoice::Mix(id.clone())),
        )
        .collect()
}

/// A prototype entry's optional `facing` member, read strictly (ADR 0022):
/// `field`, a profile object field of type `string` with `values`;
/// `resources`, 1 to [`MAXIMUM_FACINGS`] values of that field, each mapped
/// to a catalog resource; and optionally `order`, 2 to
/// [`MAXIMUM_FACINGS`] distinct values of the field, clockwise.
fn facing(
    value: &Value,
    proto: &str,
    world: &World,
    resources: &BTreeMap<String, ResourceSpec>,
    limits: PreviewLimits,
) -> Result<Facing, PreviewError> {
    let refuse = |what: &str| failure(format!("prototype {proto}: facing {what}"));
    if value.as_object().is_none() {
        return Err(refuse(
            "must be an object with field, resources and optionally order",
        ));
    }
    closed_optional(value, &["field", "resources"], &["order"])
        .map_err(|_| refuse("must be an object with field, resources and optionally order"))?;
    let field = member(value, "field")?
        .as_str()
        .ok_or_else(|| refuse("field must be a string"))?
        .to_owned();
    let values = match world
        .profile()
        .object_fields
        .field(&field)
        .map(|spec| &spec.field_type)
    {
        Some(tilewright_source::FieldType::String { values, .. }) if !values.is_empty() => values,
        _ => {
            return Err(refuse(
                "field must name a profile object field of type string with values",
            ));
        }
    };
    let value_of = |item: &Value, what: &str| -> Result<String, PreviewError> {
        item.as_str()
            .filter(|v| values.contains(*v))
            .map(str::to_owned)
            .ok_or_else(|| refuse(&format!("{what} must be values of field {field}")))
    };
    let members = member(value, "resources")?
        .as_object()
        .filter(|members| (1..=MAXIMUM_FACINGS).contains(&members.len()))
        .ok_or_else(|| {
            refuse(&format!(
                "resources must map 1 to {MAXIMUM_FACINGS} values to resources"
            ))
        })?;
    let mut mapped = BTreeMap::new();
    let mut animations = BTreeMap::new();
    for item in members {
        if !values.contains(&item.key) {
            return Err(refuse(&format!(
                "resources keys must be values of field {field}"
            )));
        }
        if mapped.contains_key(&item.key) || animations.contains_key(&item.key) {
            return Err(refuse("resources maps a value twice"));
        }
        // A value maps to one resource, or to an animation (ADR 0023).
        if item.value.as_object().is_some() {
            let what = format!("prototype {proto}: facing {} animation", item.key);
            let animation = crate::animation::read(&item.value, &what, resources, limits)?;
            animations.insert(item.key.clone(), animation);
            continue;
        }
        let resource = item
            .value
            .as_str()
            .filter(|id| resources.contains_key(*id))
            .ok_or_else(|| refuse("resources must name catalog resources or be animations"))?;
        mapped.insert(item.key.clone(), resource.to_owned());
    }
    let order = match value.get("order") {
        None => Vec::new(),
        Some(list) => {
            let items = list
                .as_array()
                .filter(|items| (2..=MAXIMUM_FACINGS).contains(&items.len()))
                .ok_or_else(|| {
                    refuse(&format!(
                        "order must list 2 to {MAXIMUM_FACINGS} values clockwise"
                    ))
                })?;
            let mut order: Vec<String> = Vec::with_capacity(items.len());
            for item in items {
                let value = value_of(item, "order")?;
                if order.contains(&value) {
                    return Err(refuse("order lists a value twice"));
                }
                order.push(value);
            }
            order
        }
    };
    Ok(Facing {
        looks: facing_looks(world, proto, &field),
        field,
        resources: mapped,
        animations,
        order,
    })
}

/// A prototype entry's optional `pivot`, `scale` and `footprint`, read
/// strictly. Ground art keeps the renderer's neutral offset and scale, so
/// `pivot` and `scale` are refused on a `ground` entry, and isometric
/// ground covers exactly one tile, so there a ground `footprint` must be
/// `[1, 1]`.
fn placement(
    p: &Value,
    proto: &str,
    anchor: Anchor,
    projection: Projection,
    art_size: (u32, u32),
    limits: PreviewLimits,
) -> Result<Placement, PreviewError> {
    let ground = anchor == Anchor::Ground;
    let isometric = matches!(projection, Projection::Isometric { .. });
    let refuse = |what: &str| {
        failure(format!(
            "prototype {proto}: {what} applies only to standing art; ground art is drawn on its tile, with no offset or scale"
        ))
    };
    let side = f64::from(limits.scene.maximum_dimension);
    let pivot = match p.get("pivot") {
        None => None,
        Some(_) if ground => return Err(refuse("pivot")),
        Some(value) => {
            let point: [f64; 2] = value
                .as_array()
                .and_then(|items| {
                    items
                        .iter()
                        .map(|v| v.as_f64().filter(|v| v.is_finite() && v.abs() <= side))
                        .collect::<Option<Vec<_>>>()
                })
                .and_then(|v| v.try_into().ok())
                .ok_or_else(|| {
                    failure(format!(
                        "prototype {proto}: pivot must be [x, y], two numbers from -{side} to {side} image pixels"
                    ))
                })?;
            Some(point)
        }
    };
    let scale = match p.get("scale") {
        None => None,
        Some(_) if ground => return Err(refuse("scale")),
        Some(value) => {
            let scale = value
                .as_f64()
                .filter(|v| (MINIMUM_SCALE..=MAXIMUM_SCALE).contains(v))
                .ok_or_else(|| {
                    failure(format!(
                        "prototype {proto}: scale must be a number from 1/64 (0.015625) to {MAXIMUM_SCALE}"
                    ))
                })?;
            Some(scale)
        }
    };
    let footprint = match p.get("footprint") {
        None => None,
        Some(value) => {
            let tiles: [u16; 2] = value
                .as_array()
                .and_then(|items| {
                    items
                        .iter()
                        .map(|v| {
                            v.as_i64()
                                .and_then(|v| u16::try_from(v).ok())
                                .filter(|v| (1..=MAXIMUM_FOOTPRINT).contains(v))
                        })
                        .collect::<Option<Vec<_>>>()
                })
                .and_then(|v| v.try_into().ok())
                .ok_or_else(|| {
                    failure(format!(
                        "prototype {proto}: footprint must be [w, h], two integers from 1 to {MAXIMUM_FOOTPRINT}"
                    ))
                })?;
            if ground && isometric && tiles != [1, 1] {
                return Err(failure(format!(
                    "prototype {proto}: isometric ground art covers exactly one tile, so its footprint must be [1, 1]"
                )));
            }
            Some(tiles)
        }
    };
    let placement = Placement {
        pivot,
        scale,
        footprint,
    };
    check_span(proto, anchor, projection, art_size, placement, limits)?;
    Ok(placement)
}

/// Refuses an entry whose art the renderer would draw wider or taller than
/// its span limit at zoom 1, which would make every view that draws it
/// fail. Standing art is scaled by the `f32` the renderer is given;
/// ground is drawn unscaled, isometric flat ground at its art's own size
/// and top-down ground across its footprint's tiles.
fn check_span(
    proto: &str,
    anchor: Anchor,
    projection: Projection,
    art_size: (u32, u32),
    placement: Placement,
    limits: PreviewLimits,
) -> Result<(), PreviewError> {
    let limit = maximum_span(limits);
    let side = f64::from(art_size.0.max(art_size.1));
    let (drawn, what) = match (anchor, projection) {
        (Anchor::Standing, _) => {
            #[allow(clippy::cast_possible_truncation)]
            let given = placement.scale.unwrap_or(1.0) as f32;
            (
                side * f64::from(given),
                format!("at scale {given} its art is"),
            )
        }
        (Anchor::Ground, Projection::Isometric { .. }) => (side, "as ground its art is".into()),
        (Anchor::Ground, Projection::TopDown { tile_size }) => {
            let [w, h] = placement.tiles();
            (
                f64::from(w.max(h)) * f64::from(tile_size),
                "as ground its footprint's tiles are".into(),
            )
        }
    };
    if drawn > limit {
        return Err(failure(format!(
            "prototype {proto}: {what} {drawn} pixels a side, over the renderer's limit of {limit} pixels"
        )));
    }
    Ok(())
}

/// Refuses an animation the entry's placement cannot draw (ADR 0023):
/// every frame shares the entry's pivot and scale, so a `pivot` needs
/// frames of one size (per-frame pivots are not offered yet), and each
/// frame size must pass [`check_span`]. The catalog gives no glow, so the
/// renderer's glow radius bound never applies to catalog art.
fn check_frames(
    what: &str,
    proto: &str,
    animation: &CatalogAnimation,
    (anchor, projection, placement): (Anchor, Projection, Placement),
    resources: &BTreeMap<String, ResourceSpec>,
    limits: PreviewLimits,
) -> Result<(), PreviewError> {
    let sizes: BTreeSet<(u32, u32)> = animation.sizes(resources).collect();
    if placement.pivot.is_some() && sizes.len() > 1 {
        return Err(failure(format!(
            "{what} frames differ in size, so the entry's pivot cannot place them all; give every frame one size, or leave pivot out"
        )));
    }
    // Each size once, named by its first frame.
    let mut checked = BTreeSet::new();
    for (index, size) in animation.sizes(resources).enumerate() {
        if !checked.insert(size) {
            continue;
        }
        check_span(proto, anchor, projection, size, placement, limits).map_err(|error| {
            let why = error
                .0
                .strip_prefix(&format!("prototype {proto}: "))
                .unwrap_or(&error.0)
                .to_owned();
            failure(format!("{what} frames[{index}]: {why}"))
        })?;
    }
    Ok(())
}

fn editing_specs(
    document: &Document,
    e: &Value,
    world: &World,
    prototypes: &BTreeMap<String, PrototypeEntry>,
) -> Result<EditingCapabilities, PreviewError> {
    closed_optional(
        e,
        &["movable_uids", "terrain", "fields"],
        &[
            "objects",
            "zones",
            "anchors",
            "palettes",
            "heights",
            "stamps",
            "scatters",
            "area",
            "road_styles",
        ],
    )?;
    let mut editing = EditingCapabilities::default();
    for uid in array(member(e, "movable_uids")?)? {
        let uid = identifier(uid)?;
        if world
            .object_location(&uid)
            .is_none_or(|l| l.path.len() != 1)
            || !editing.movable_uids.insert(uid)
        {
            return Err(failure("invalid or duplicate movable UID"));
        }
    }
    for t in array(member(e, "terrain")?)? {
        closed_optional(t, &["grid", "values"], &["erase"])?;
        let grid = identifier(member(t, "grid")?)?;
        let erase = match t.get("erase") {
            None => false,
            Some(erase) => erase
                .as_bool()
                .ok_or_else(|| failure("terrain erase must be true or false"))?,
        };
        if !world.profile().ground_layers.contains(&grid) {
            return Err(failure("unknown editable grid"));
        }
        let mut values = BTreeSet::new();
        for value in array(member(t, "values")?)? {
            let proto = identifier(value)?;
            if !prototypes.contains_key(&proto) || !values.insert(proto) {
                return Err(failure("invalid or duplicate terrain capability"));
            }
        }
        if values.is_empty() || editing.terrain.contains_key(&grid) {
            return Err(failure("duplicate or empty terrain capability"));
        }
        if erase {
            editing.terrain_erase.insert(grid.clone());
        }
        editing.terrain.insert(grid, values);
    }
    for f in array(member(e, "fields")?)? {
        closed(f, &["uid", "field"])?;
        let uid = identifier(member(f, "uid")?)?;
        let field = identifier(member(f, "field")?)?;
        if world.object(&uid).is_none()
            || world.profile().object_fields.field(&field).is_none()
            || !editing.fields.insert((uid, field))
        {
            return Err(failure("invalid or duplicate field capability"));
        }
    }
    if let Some(objects) = e.get("objects") {
        editing.objects = object_grants(document, objects, world, prototypes)?;
    }
    if let Some(zones) = e.get("zones") {
        editing.zones = zone_grant(zones)?;
    }
    if let Some(anchors) = e.get("anchors") {
        closed(anchors, &["edit"])?;
        editing.anchors = AnchorGrant {
            edit: member(anchors, "edit")?
                .as_bool()
                .ok_or_else(|| failure("anchor capability flags must be true or false"))?,
        };
    }
    if let Some(palettes) = e.get("palettes") {
        editing.palettes = palette_specs(palettes, &editing.terrain)?;
    }
    if let Some(heights) = e.get("heights") {
        editing.heights = Some(height_grant(heights)?);
    }
    if let Some(stamps) = e.get("stamps") {
        editing.stamps = stamp_specs(stamps, &editing.objects, world)?;
    }
    if let Some(scatters) = e.get("scatters") {
        editing.scatters = scatter_specs(scatters, &editing.objects, world, prototypes)?;
    }
    if let Some(styles) = e.get("road_styles") {
        editing.road_styles = road_style_specs(styles, &editing)?;
    }
    Ok(editing)
}

/// `editing.zones`: `{paint, manage}`, each true or false.
fn zone_grant(value: &Value) -> Result<ZoneGrant, PreviewError> {
    closed(value, &["paint", "manage"])?;
    let flag = |key| {
        member(value, key)?
            .as_bool()
            .ok_or_else(|| failure("zone capability flags must be true or false"))
    };
    Ok(ZoneGrant {
        paint: flag("paint")?,
        manage: flag("manage")?,
    })
}

/// `editing.heights`: `{min, max}`, integers with
/// `-MAXIMUM_HEIGHT <= min < max <= MAXIMUM_HEIGHT`. A single value would
/// allow no raise or lower, so it is refused.
fn height_grant(value: &Value) -> Result<HeightGrant, PreviewError> {
    closed(value, &["min", "max"])?;
    let end = |key| {
        integer(member(value, key)?)
            .ok()
            .and_then(|end| i32::try_from(end).ok())
            .filter(|end| (-MAXIMUM_HEIGHT..=MAXIMUM_HEIGHT).contains(end))
            .ok_or_else(|| {
                failure(format!(
                    "heights {key} must be an integer from -1024 to 1024"
                ))
            })
    };
    let (min, max) = (end("min")?, end("max")?);
    if min >= max {
        return Err(failure("heights min must be below max"));
    }
    Ok(HeightGrant { min, max })
}

/// `editing.palettes`: `[{name, grid, entries: [{value, weight}]}]`. Every
/// value must be granted on the palette's grid by `editing.terrain`.
fn palette_specs(
    value: &Value,
    terrain: &BTreeMap<String, BTreeSet<String>>,
) -> Result<BTreeMap<String, Palette>, PreviewError> {
    let list = array(value)?;
    if list.len() > MAXIMUM_PALETTES {
        return Err(failure("too many palettes"));
    }
    let mut palettes = BTreeMap::new();
    for (index, p) in list.iter().enumerate() {
        // Before its name is known to be a short identifier, a palette is
        // named by its place in the list; after, by its name, which is then
        // safe to quote.
        let place = |error: PreviewError| failure(format!("palette {}: {}", index + 1, error.0));
        closed(p, &["name", "grid", "entries"]).map_err(place)?;
        let name = identifier(member(p, "name").map_err(place)?).map_err(place)?;
        if name.len() > MAXIMUM_PALETTE_NAME_BYTES {
            return Err(place(failure("palette name too long")));
        }
        let named = |error: PreviewError| failure(format!("palette {name}: {}", error.0));
        let grid = identifier(member(p, "grid").map_err(named)?).map_err(named)?;
        let granted = terrain
            .get(&grid)
            .ok_or_else(|| named(failure("palette grid has no terrain capability")))?;
        let items = array(member(p, "entries").map_err(named)?).map_err(named)?;
        if items.is_empty() || items.len() > MAXIMUM_PALETTE_ENTRIES {
            return Err(named(failure("a palette holds 1 to 32 entries")));
        }
        let mut entries = BTreeMap::new();
        for entry in items {
            closed(entry, &["value", "weight"]).map_err(named)?;
            let value = identifier(member(entry, "value").map_err(named)?).map_err(named)?;
            let valued =
                |error: PreviewError| failure(format!("palette {name} value {value}: {}", error.0));
            if !granted.contains(&value) {
                return Err(valued(failure("palette value is not granted on its grid")));
            }
            let weight = integer(member(entry, "weight").map_err(valued)?)
                .ok()
                .and_then(|weight| u32::try_from(weight).ok())
                .filter(|weight| (1..=MAXIMUM_PALETTE_WEIGHT).contains(weight))
                .ok_or_else(|| {
                    valued(failure("palette weight must be an integer from 1 to 10000"))
                })?;
            if entries.contains_key(&value) {
                return Err(valued(failure("duplicate palette value")));
            }
            entries.insert(value, weight);
        }
        if palettes.contains_key(&name) {
            return Err(named(failure("duplicate palette name")));
        }
        palettes.insert(name, Palette { grid, entries });
    }
    Ok(palettes)
}

/// `editing.scatters`: `[{name, entries: [{proto, mix | variant, weight}],
/// density, distance, ground: {grid, values}}]`, `mix`, `variant` and
/// `ground` optional. Every prototype must be granted by `editing.objects`
/// and have the look its entry names.
fn scatter_specs(
    value: &Value,
    objects: &BTreeMap<String, ObjectGrant>,
    world: &World,
    prototypes: &BTreeMap<String, PrototypeEntry>,
) -> Result<BTreeMap<String, ObjectScatter>, PreviewError> {
    let list = array(value)?;
    if list.len() > MAXIMUM_SCATTERS {
        return Err(failure("too many scatters"));
    }
    let mut scatters = BTreeMap::new();
    for (index, s) in list.iter().enumerate() {
        // As for palettes: named by its place in the list until its name is
        // known to be a short identifier, then by its name.
        let place = |error: PreviewError| failure(format!("scatter {}: {}", index + 1, error.0));
        closed_optional(s, &["name", "entries", "density", "distance"], &["ground"])
            .map_err(place)?;
        let name = identifier(member(s, "name").map_err(place)?).map_err(place)?;
        if name.len() > MAXIMUM_SCATTER_NAME_BYTES {
            return Err(place(failure("scatter name too long")));
        }
        let named = |error: PreviewError| failure(format!("scatter {name}: {}", error.0));
        let items = array(member(s, "entries").map_err(named)?).map_err(named)?;
        if items.is_empty() || items.len() > MAXIMUM_SCATTER_ENTRIES {
            return Err(named(failure("a scatter holds 1 to 32 entries")));
        }
        let mut entries = Vec::with_capacity(items.len());
        for (number, item) in items.iter().enumerate() {
            entries.push(scatter_entry(item, objects, world).map_err(|error| {
                failure(format!("scatter {name} entry {}: {}", number + 1, error.0))
            })?);
        }
        let density = bounded(s, "density", MAXIMUM_SCATTER_DENSITY).map_err(named)?;
        let distance = bounded(s, "distance", MAXIMUM_SCATTER_DISTANCE).map_err(named)?;
        let ground = s
            .get("ground")
            .map(|ground| scatter_ground(ground, world, prototypes))
            .transpose()
            .map_err(named)?;
        if scatters.contains_key(&name) {
            return Err(named(failure("duplicate scatter name")));
        }
        scatters.insert(
            name,
            ObjectScatter {
                entries,
                density,
                distance,
                ground,
            },
        );
    }
    Ok(scatters)
}

/// Integer member `key` of `value`, from 1 to `maximum`.
fn bounded(value: &Value, key: &str, maximum: u16) -> Result<u16, PreviewError> {
    integer(member(value, key)?)
        .ok()
        .and_then(|number| u16::try_from(number).ok())
        .filter(|number| (1..=maximum).contains(number))
        .ok_or_else(|| failure(format!("{key} must be an integer from 1 to {maximum}")))
}

fn scatter_entry(
    item: &Value,
    objects: &BTreeMap<String, ObjectGrant>,
    world: &World,
) -> Result<ScatterEntry, PreviewError> {
    closed_optional(item, &["proto", "weight"], &["mix", "variant"])?;
    let proto = identifier(member(item, "proto")?)?;
    if !objects.contains_key(&proto) {
        return Err(failure(
            "scatter prototype is not granted by editing.objects",
        ));
    }
    let look = look(item, &proto, world)?;
    let weight = integer(member(item, "weight")?)
        .ok()
        .and_then(|weight| u32::try_from(weight).ok())
        .filter(|weight| (1..=MAXIMUM_SCATTER_WEIGHT).contains(weight))
        .ok_or_else(|| failure("weight must be an integer from 1 to 10000"))?;
    Ok(ScatterEntry {
        proto,
        look,
        weight,
    })
}

/// The look an entry or a stamp object of `proto` names with `mix` or
/// `variant` (ADR 0025), one the prototype has; `None` without either.
fn look(item: &Value, proto: &str, world: &World) -> Result<Option<VariantChoice>, PreviewError> {
    let look = match (item.get("mix"), item.get("variant")) {
        (None, None) => None,
        (Some(mix), None) => Some(VariantChoice::Mix(identifier(mix)?)),
        (None, Some(variant)) => Some(VariantChoice::Variant(identifier(variant)?)),
        (Some(_), Some(_)) => {
            return Err(failure("an object has mix or variant, not both"));
        }
    };
    let offered = match (&look, world.variants(proto)) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(VariantChoice::Mix(id)), Some(all)) => all.mixes().contains_key(id),
        (Some(VariantChoice::Variant(id)), Some(all)) => all.variants().contains_key(id),
    };
    if !offered {
        return Err(failure("the prototype has no such mix or variant"));
    }
    Ok(look)
}

fn scatter_ground(
    value: &Value,
    world: &World,
    prototypes: &BTreeMap<String, PrototypeEntry>,
) -> Result<ScatterGround, PreviewError> {
    closed(value, &["grid", "values"])?;
    let grid = identifier(member(value, "grid")?)?;
    if !world.profile().ground_layers.contains(&grid) {
        return Err(failure("ground grid is not one of the profile's"));
    }
    let items = array(member(value, "values")?)?;
    if items.is_empty() || items.len() > MAXIMUM_SCATTER_GROUND {
        return Err(failure("ground holds 1 to 256 values"));
    }
    let mut values = BTreeSet::new();
    for item in items {
        let proto = identifier(item)?;
        if !prototypes.contains_key(&proto) || !values.insert(proto) {
            return Err(failure("unknown or duplicate ground value"));
        }
    }
    Ok(ScatterGround {
        grid,
        values: values.into_iter().collect(),
    })
}

/// `editing.stamps`: `[{name, objects: [{proto, offset: [dx, dy], mix |
/// variant}]}]`. Every prototype must be granted by `editing.objects` and
/// have the look its object names, if any, so a catalog stamp can
/// always be placed wherever it fits in the view.
fn stamp_specs(
    value: &Value,
    objects: &BTreeMap<String, ObjectGrant>,
    world: &World,
) -> Result<BTreeMap<String, Stamp>, PreviewError> {
    let list = array(value)?;
    if list.len() > MAXIMUM_STAMPS {
        return Err(failure("too many stamps"));
    }
    let mut stamps = BTreeMap::new();
    for (index, s) in list.iter().enumerate() {
        // As for palettes: named by its place in the list until its name is
        // known to be a short identifier, then by its name.
        let place = |error: PreviewError| failure(format!("stamp {}: {}", index + 1, error.0));
        closed(s, &["name", "objects"]).map_err(place)?;
        let name = identifier(member(s, "name").map_err(place)?).map_err(place)?;
        if name.len() > MAXIMUM_STAMP_NAME_BYTES {
            return Err(place(failure("stamp name too long")));
        }
        let named = |error: PreviewError| failure(format!("stamp {name}: {}", error.0));
        let items = array(member(s, "objects").map_err(named)?).map_err(named)?;
        if items.is_empty() || items.len() > MAXIMUM_STAMP_MEMBERS {
            return Err(named(failure("a stamp holds 1 to 64 objects")));
        }
        let mut members = Vec::with_capacity(items.len());
        for (number, item) in items.iter().enumerate() {
            let object = |error: PreviewError| {
                failure(format!("stamp {name} object {}: {}", number + 1, error.0))
            };
            closed_optional(item, &["proto", "offset"], &["mix", "variant"]).map_err(object)?;
            let proto = identifier(member(item, "proto").map_err(object)?).map_err(object)?;
            if !objects.contains_key(&proto) {
                return Err(object(failure(
                    "stamp prototype is not granted by editing.objects",
                )));
            }
            let offset = stamp_offset(member(item, "offset").map_err(object)?).map_err(object)?;
            let look = look(item, &proto, world).map_err(object)?;
            members.push(StampMember {
                proto,
                offset,
                look,
            });
        }
        if stamps.contains_key(&name) {
            return Err(named(failure("duplicate stamp name")));
        }
        stamps.insert(name, Stamp { objects: members });
    }
    Ok(stamps)
}

/// `editing.road_styles`: `[{name, grid, center, radius, bank?,
/// heights?, walls?}]`. `center` is `{value}` or `{palette}`; `bank` is
/// `{value, width}` or `{palette, width}`; `heights` is `"none"`,
/// `"grade"` or `{carve}`; `walls` is `{pieces: {"1": proto, ...,
/// "15": proto}}`. Every value must be granted on the style's grid, every
/// palette must be an `editing.palettes` entry on it, `"grade"` or a
/// carve needs `editing.heights`, and every wall piece needs an
/// `editing.objects` grant, and a style with walls needs a radius of at
/// least 1. Any other member refuses the whole catalog, as every unknown
/// member does.
fn road_style_specs(
    value: &Value,
    editing: &EditingCapabilities,
) -> Result<BTreeMap<String, RoadStyle>, PreviewError> {
    let list = array(value)?;
    if list.len() > MAXIMUM_ROAD_STYLES {
        return Err(failure("too many road styles"));
    }
    let mut styles = BTreeMap::new();
    for (index, s) in list.iter().enumerate() {
        // As for palettes: named by its place in the list until its name is
        // known to be a short identifier, then by its name.
        let place = |error: PreviewError| failure(format!("road style {}: {}", index + 1, error.0));
        closed_optional(
            s,
            &["name", "grid", "center", "radius"],
            &["bank", "heights", "walls"],
        )
        .map_err(place)?;
        let name = identifier(member(s, "name").map_err(place)?).map_err(place)?;
        if name.len() > MAXIMUM_ROAD_STYLE_NAME_BYTES {
            return Err(place(failure("road style name too long")));
        }
        let named = |error: PreviewError| failure(format!("road style {name}: {}", error.0));
        let grid = identifier(member(s, "grid").map_err(named)?).map_err(named)?;
        let granted = editing
            .terrain
            .get(&grid)
            .ok_or_else(|| named(failure("road style grid has no terrain capability")))?;
        let center = road_paint(
            member(s, "center").map_err(named)?,
            &[],
            &grid,
            granted,
            editing,
        )
        .map_err(|error| named(failure(format!("center: {}", error.0))))?;
        let radius = integer(member(s, "radius").map_err(named)?)
            .ok()
            .and_then(|radius| u16::try_from(radius).ok())
            .filter(|radius| *radius <= MAXIMUM_ROAD_RADIUS)
            .ok_or_else(|| named(failure("road style radius must be an integer from 0 to 8")))?;
        let bank = match s.get("bank") {
            None => None,
            Some(bank) => Some(
                road_bank(bank, &grid, granted, editing)
                    .map_err(|error| named(failure(format!("bank: {}", error.0))))?,
            ),
        };
        let heights = match s.get("heights") {
            None => RoadHeights::None,
            Some(heights) => road_heights(heights).map_err(named)?,
        };
        if heights != RoadHeights::None && editing.heights.is_none() {
            return Err(named(failure(
                "road style heights need the editing.heights grant",
            )));
        }
        let walls = match s.get("walls") {
            None => None,
            Some(walls) => Some(
                road_walls(walls, &editing.objects)
                    .map_err(|error| named(failure(format!("walls: {}", error.0))))?,
            ),
        };
        // A wall's 4-connected line steps off a radius-0 centre on
        // diagonals; a radius of 1 covers it (decisions/0020-road-walls.md).
        if walls.is_some() && radius == 0 {
            return Err(named(failure(
                "road style walls need a radius of at least 1",
            )));
        }
        if styles.contains_key(&name) {
            return Err(named(failure("duplicate road style name")));
        }
        styles.insert(
            name,
            RoadStyle {
                grid,
                center,
                radius,
                bank,
                heights,
                walls,
            },
        );
    }
    Ok(styles)
}

/// A road style's `center`, or a bank without its `width` (`extra`):
/// exactly one of `value` and `palette`.
fn road_paint(
    value: &Value,
    extra: &[&str],
    grid: &str,
    granted: &BTreeSet<String>,
    editing: &EditingCapabilities,
) -> Result<RoadPaint, PreviewError> {
    let object = value
        .as_object()
        .ok_or_else(|| failure("expected object"))?;
    let has = |key: &str| object.iter().any(|member| member.key == key);
    if has("value") {
        closed_optional(value, &["value"], extra)?;
        let proto = identifier(member(value, "value")?)?;
        if !granted.contains(&proto) {
            return Err(failure("road style value is not granted on its grid"));
        }
        return Ok(RoadPaint::Value(proto));
    }
    closed_optional(value, &["palette"], extra)?;
    let palette = identifier(member(value, "palette")?)?;
    if editing
        .palettes
        .get(&palette)
        .is_none_or(|found| found.grid != grid)
    {
        return Err(failure(
            "road style palette is not an editing.palettes entry on its grid",
        ));
    }
    Ok(RoadPaint::Palette(palette))
}

/// A road style's `bank`: `{value, width}` or `{palette, width}`.
fn road_bank(
    value: &Value,
    grid: &str,
    granted: &BTreeSet<String>,
    editing: &EditingCapabilities,
) -> Result<RoadBank, PreviewError> {
    let paint = road_paint(value, &["width"], grid, granted, editing)?;
    let width = integer(member(value, "width")?)
        .ok()
        .and_then(|width| u16::try_from(width).ok())
        .filter(|width| (1..=MAXIMUM_ROAD_BANK_WIDTH).contains(width))
        .ok_or_else(|| failure("bank width must be an integer from 1 to 4"))?;
    Ok(RoadBank { paint, width })
}

/// A road style's `walls`: `{pieces}`, where `pieces` names a prototype
/// for every sides mask from 1 to 15, keyed by the mask in decimal
/// (`"1"` to `"15"`, no other key, `"0"` included), each granted by
/// `objects`.
fn road_walls(
    value: &Value,
    objects: &BTreeMap<String, ObjectGrant>,
) -> Result<RoadWalls, PreviewError> {
    closed(value, &["pieces"])?;
    let table = member(value, "pieces")?;
    let keys: Vec<String> = ROAD_WALL_MASKS.map(|mask| mask.to_string()).collect();
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    closed(table, &keys).map_err(|_| {
        failure("pieces must name a prototype for every sides mask from \"1\" to \"15\", and nothing else")
    })?;
    let mut pieces = BTreeMap::new();
    for mask in ROAD_WALL_MASKS {
        let piece = identifier(member(table, &mask.to_string())?)?;
        if !objects.contains_key(&piece) {
            return Err(failure(format!(
                "the piece for mask {mask} is not granted by editing.objects"
            )));
        }
        pieces.insert(mask, piece);
    }
    Ok(RoadWalls { pieces })
}

/// A road style's `heights`: `"none"`, `"grade"` or `{carve: depth}`.
fn road_heights(value: &Value) -> Result<RoadHeights, PreviewError> {
    match value.as_str() {
        Some("none") => return Ok(RoadHeights::None),
        Some("grade") => return Ok(RoadHeights::Grade),
        Some(_) => {
            return Err(failure(
                "road style heights must be \"none\", \"grade\" or {\"carve\": depth}",
            ));
        }
        None => {}
    }
    closed(value, &["carve"]).map_err(|_| {
        failure("road style heights must be \"none\", \"grade\" or {\"carve\": depth}")
    })?;
    let depth = integer(member(value, "carve")?)
        .ok()
        .and_then(|depth| i32::try_from(depth).ok())
        .filter(|depth| (1..=MAXIMUM_ROAD_CARVE_DEPTH).contains(depth))
        .ok_or_else(|| failure("road style carve depth must be an integer from 1 to 2048"))?;
    Ok(RoadHeights::Carve(depth))
}

/// A stamp object's `offset`: exactly two integers, each within
/// [`MAXIMUM_STAMP_MEMBER_OFFSET`] either way.
fn stamp_offset(value: &Value) -> Result<[i64; 2], PreviewError> {
    let refused = || failure("stamp offset must be two integers from -4095 to 4095");
    let [dx, dy] = value.as_array().ok_or_else(refused)? else {
        return Err(refused());
    };
    let bounded = |value: &Value| {
        value
            .as_i64()
            .filter(|delta| delta.unsigned_abs() <= MAXIMUM_STAMP_MEMBER_OFFSET.unsigned_abs())
            .ok_or_else(refused)
    };
    Ok([bounded(dx)?, bounded(dy)?])
}

/// `editing.objects`: `[{proto, layer, fields?, defaults?, portal?}]`, one
/// entry per prototype.
fn object_grants(
    document: &Document,
    value: &Value,
    world: &World,
    prototypes: &BTreeMap<String, PrototypeEntry>,
) -> Result<BTreeMap<String, ObjectGrant>, PreviewError> {
    let mut grants = BTreeMap::new();
    for entry in array(value)? {
        closed_optional(
            entry,
            &["proto", "layer"],
            &["fields", "defaults", "portal"],
        )?;
        let proto = identifier(member(entry, "proto")?)?;
        if !prototypes.contains_key(&proto) {
            return Err(failure("object capability names an unmapped prototype"));
        }
        let layer = identifier(member(entry, "layer")?)?;
        if world.profile().render_layer_index(&layer).is_none() {
            return Err(failure("object capability names an unknown render layer"));
        }
        let mut fields = BTreeSet::new();
        if let Some(names) = entry.get("fields") {
            for name in array(names)? {
                let field = identifier(name)?;
                if world.profile().object_fields.field(&field).is_none() || !fields.insert(field) {
                    return Err(failure("invalid or duplicate object field capability"));
                }
            }
        }
        let defaults = match entry.get("defaults") {
            Some(values) => object_defaults(document, values, world)?,
            None => Vec::new(),
        };
        let portal = match entry.get("portal") {
            Some(flag) => flag
                .as_bool()
                .ok_or_else(|| failure("object capability portal must be true or false"))?,
            None => false,
        };
        if grants
            .insert(
                proto,
                ObjectGrant {
                    layer,
                    fields,
                    defaults,
                    portal,
                },
            )
            .is_some()
        {
            return Err(failure("duplicate object capability prototype"));
        }
    }
    Ok(grants)
}

/// Size limit of one entry's `defaults`: the canonical JSON bytes of its
/// values, names not counted, like a field edit's value.
const MAXIMUM_DEFAULTS_BYTES: usize = 65536;

/// `defaults`: `{field: value}` for profile object fields. Each value is
/// checked against its field's type here; the contents of structured
/// (`json`, `list`, `object`) values are left to World, which validates the
/// whole object again when a placement is prepared and refuses it there.
fn object_defaults(
    document: &Document,
    value: &Value,
    world: &World,
) -> Result<Vec<(String, String)>, PreviewError> {
    let members = value
        .as_object()
        .ok_or_else(|| failure("object defaults must be an object"))?;
    let mut defaults: Vec<(String, String)> = Vec::new();
    let mut bytes = 0usize;
    for member in members {
        let name = &member.key;
        let spec = world
            .profile()
            .object_fields
            .field(name)
            .ok_or_else(|| failure("object defaults name an unknown object field"))?;
        if defaults.iter().any(|(existing, _)| existing == name) {
            return Err(failure("duplicate object default field"));
        }
        default_value(&spec.field_type, &member.value, world)
            .map_err(|reason| failure(format!("object default {name}: {reason}")))?;
        let canonical = document.canonical(&member.value);
        bytes = bytes
            .checked_add(canonical.len())
            .filter(|total| *total <= MAXIMUM_DEFAULTS_BYTES)
            .ok_or_else(|| failure("object defaults exceed their byte budget"))?;
        defaults.push((name.clone(), canonical));
    }
    Ok(defaults)
}

/// The type check a placement relies on before World sees the object.
fn default_value(
    kind: &tilewright_source::FieldType,
    value: &Value,
    world: &World,
) -> Result<(), &'static str> {
    use tilewright_source::FieldType;
    let valid = match kind {
        FieldType::Boolean => value.as_bool().is_some(),
        FieldType::Integer { minimum, maximum } => value
            .as_i64()
            .is_some_and(|v| (*minimum..=*maximum).contains(&v)),
        FieldType::Number { minimum, maximum } => value
            .as_f64()
            .is_some_and(|v| v.is_finite() && *minimum <= v && v <= *maximum),
        FieldType::String {
            maximum_length,
            values,
        } => value.as_str().is_some_and(|text| {
            text.chars().count() <= *maximum_length && (values.is_empty() || values.contains(text))
        }),
        FieldType::Reference { target } => value.as_str().is_some_and(|id| {
            world
                .definitions()
                .contains_key(&(target.clone(), id.to_owned()))
        }),
        FieldType::List { .. } => value.as_array().is_some(),
        FieldType::Object { .. } => value.as_object().is_some(),
        FieldType::Json => true,
    };
    if valid {
        Ok(())
    } else {
        Err("value does not match the profile field type")
    }
}
