// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Local input only; every edit leaves this module as a Session action.
use crate::area_erase::AreaErase;
use crate::brush::{Brush, Stroke, StrokeTarget};
use crate::cliff::Side;
use crate::draw_road::StyledRoad;
use crate::field_input::{FieldInput, SharedInput};
use crate::line_stroke::{LineShape, LineStroke};
use crate::road::{MAXIMUM_ROAD_POINTS, Road, StyledEnd};
use crate::scatter_brush::ScatterBrush;
use crate::stack_order::{self, StackMove};
use crate::text_input::{TextInputSnapshot, TextRevision, TextSelection};
use crate::{
    Action, SelectionKey,
    inspector::{
        Inspector, MAX_CHOICES, MAX_INPUT_BYTES, SelectionSummary, SnapshotStamp, scalar_text,
    },
};
use serde_json::Value;
use std::fmt;
use tilewright_editor_preview::{ObjectScatter, PreviewCatalog, ScatterEntry};
use tilewright_source::{DEFAULT_MIX, FieldType, VariantChoice, World};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ToolMode {
    #[default]
    Select,
    Move,
    Terrain,
    /// Click a tile to place the chosen prototype there.
    Place,
    /// Show every tile's zone; drag to paint the chosen zone when the
    /// catalog grants `editing.zones.paint`.
    Zone,
    /// Show anchor and portal badges and the plane's anchors; a click
    /// selects a tile. With `editing.anchors.edit`, create an anchor on the
    /// selected tile, move the chosen one there, or delete an unreferenced
    /// one.
    Anchor,
    /// Raise or lower tile heights with the brush, by a flat step once per
    /// stroke, when the catalog grants `editing.heights`. Entering it shows
    /// the height tint; leaving it puts the tint back as it was.
    Sculpt,
}

/// What a press-drag does in Sculpt mode. Kept across modes like the
/// brush. Raise and lower are [`crate::sculpt`]'s `adjust_heights`;
/// flatten is its `flatten_heights`, to the height under the press; smooth
/// is its `smooth_heights`, with kernel [`crate::sculpt::SMOOTH_KERNEL`].
/// Ramp and cliff take only the press and the release
/// ([`crate::line_stroke`]): a ramp is a `ramp_heights` between the
/// heights under them, a cliff a `cliff_heights` from the height under the
/// press down to the height just across the line on the chosen side.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SculptTool {
    #[default]
    Raise,
    Lower,
    Flatten,
    Smooth,
    Ramp,
    Cliff,
}
impl SculptTool {
    pub const ALL: [Self; 6] = [
        Self::Raise,
        Self::Lower,
        Self::Flatten,
        Self::Smooth,
        Self::Ramp,
        Self::Cliff,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Raise => "raise",
            Self::Lower => "lower",
            Self::Flatten => "flatten",
            Self::Smooth => "smooth",
            Self::Ramp => "ramp",
            Self::Cliff => "cliff",
        }
    }
    /// The next tool in [`Self::ALL`], wrapping (what F and the pinned
    /// sidebar row choose).
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Raise => Self::Lower,
            Self::Lower => Self::Flatten,
            Self::Flatten => Self::Smooth,
            Self::Smooth => Self::Ramp,
            Self::Ramp => Self::Cliff,
            Self::Cliff => Self::Raise,
        }
    }
    /// Whether the step (1 or 8) applies: to raise and lower; not to
    /// flatten, whose stroke sets one height, nor to smooth, whose kernel
    /// has one fixed strength, nor to a ramp or a cliff, whose two heights
    /// are both sampled.
    pub const fn stepped(self) -> bool {
        matches!(self, Self::Raise | Self::Lower)
    }
    /// Whether a drag records only its two ends ([`crate::line_stroke`]).
    pub const fn line(self) -> bool {
        matches!(self, Self::Ramp | Self::Cliff)
    }
}

/// The steps Sculpt mode offers: how far one stroke raises or lowers.
pub const SCULPT_STEPS: [u16; 2] = [1, 8];

/// What the zone brush paints.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ZoneChoice {
    /// A zone of the active view's plane.
    Zone(String),
    /// Empty the cells, so they show the plane's default zone again.
    Default,
}
impl ZoneChoice {
    /// The `zone` cell value this choice writes; `None` empties the cell.
    pub fn value(&self) -> Option<&str> {
        match self {
            Self::Zone(zone) => Some(zone),
            Self::Default => None,
        }
    }
}

/// The zones of the active view's plane, sorted by id: the zone palette.
/// It lists the plane's definitions whether or not painting is granted.
pub fn zone_palette<'w>(world: &'w World, catalog: &PreviewCatalog) -> Vec<&'w str> {
    let (plane, _, _) = catalog.view();
    world.planes().get(plane).map_or_else(Vec::new, |plane| {
        plane
            .zones
            .keys()
            .map(String::as_str)
            .take(MAX_CHOICES)
            .collect()
    })
}

/// What a press does with the chosen terrain in Terrain mode.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TerrainRule {
    /// Drag the brush: every covered cell ([`Action::PaintStroke`]).
    #[default]
    Brush,
    /// Click: the region joined to the cell through edge neighbours that
    /// holds its terrain, within the view ([`Action::FillTerrain`] with
    /// `contiguous`).
    Fill,
    /// Click: every cell of the view that holds the cell's terrain
    /// ([`Action::FillTerrain`] without `contiguous`).
    Replace,
    /// Click tiles one after another; finishing the line paints or
    /// scatters the brush along it as one stroke ([`crate::road`]).
    Road,
}
impl TerrainRule {
    pub const ALL: [Self; 4] = [Self::Brush, Self::Fill, Self::Replace, Self::Road];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Brush => "brush",
            Self::Fill => "fill",
            Self::Replace => "replace",
            Self::Road => "road",
        }
    }
    /// The next rule in [`TerrainRule::ALL`], after the last the first.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Brush => Self::Fill,
            Self::Fill => Self::Replace,
            Self::Replace => Self::Road,
            Self::Road => Self::Brush,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerrainChoice {
    pub grid: String,
    pub prototype: String,
}

/// Only explicit capabilities appear; palette selection never implies placement.
pub fn terrain_palette(catalog: &PreviewCatalog) -> Vec<TerrainChoice> {
    catalog
        .editing()
        .terrain
        .iter()
        .flat_map(|(grid, prototypes)| {
            prototypes.iter().map(move |prototype| TerrainChoice {
                grid: grid.clone(),
                prototype: prototype.clone(),
            })
        })
        .take(MAX_CHOICES)
        .collect()
}

/// What a terrain palette value is in the World format's terrain
/// transitions (FORMAT.md section 13) on its grid: the palette names its
/// rows by this, and the `catalog` report lists it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerrainName<'w> {
    /// The value is the first prototype of the terrain with this id: what
    /// a brush that paints the terrain writes.
    Terrain(&'w str),
    /// The value is another prototype of the terrain with this id: a
    /// variant, which counts as the terrain where it is painted.
    Variant(&'w str),
    /// The grid is the terrain layer, but the value is in no terrain.
    Unnamed,
    /// The profile has no transitions or the grid is not its terrain
    /// layer, so no value there is a terrain.
    Ungoverned,
}

impl<'w> TerrainName<'w> {
    /// The terrain the value counts as, if any.
    #[must_use]
    pub const fn terrain(self) -> Option<&'w str> {
        match self {
            Self::Terrain(id) | Self::Variant(id) => Some(id),
            Self::Unnamed | Self::Ungoverned => None,
        }
    }
}

/// What `value` on ground grid `grid` is in `world`'s terrain transitions.
pub fn terrain_name<'w>(world: &'w World, grid: &str, value: &str) -> TerrainName<'w> {
    let profile = world.profile();
    let Some(transitions) = profile.transitions.as_deref() else {
        return TerrainName::Ungoverned;
    };
    if profile
        .ground_layers
        .get(transitions.terrain_layer())
        .is_none_or(|layer| layer != grid)
    {
        return TerrainName::Ungoverned;
    }
    // The loader lets a prototype be in at most one terrain.
    transitions
        .terrain_of(value)
        .and_then(|index| transitions.terrains().get(index))
        .map_or(TerrainName::Unnamed, |terrain| {
            if terrain.protos.first().is_some_and(|first| first == value) {
                TerrainName::Terrain(&terrain.id)
            } else {
                TerrainName::Variant(&terrain.id)
            }
        })
}

/// The Terrain-mode palette row of `choice` in full: its grid, then the
/// terrain it paints by the terrain's own id, with the value it writes when
/// that differs; a variant or a value in no terrain on the terrain layer
/// says so, and a value on another grid is named as it is.
pub fn terrain_label(world: &World, choice: &TerrainChoice) -> String {
    let (prefix, suffix) = &terrain_label_variants(world, choice)[0];
    format!("{prefix}{}{suffix}", choice.prototype)
}

/// The `(prefix, suffix)` texts around a terrain palette row's value, from
/// the full label ([`terrain_label`]) to the shortest, for a sidebar that
/// fits the first whose whole text fits and else elides the value in its
/// middle after the last prefix. The value, which tells two rows apart and
/// is what the row writes, is kept in every one; the grid goes first, then
/// the words, then a long terrain id is shortened.
pub fn terrain_label_variants(world: &World, choice: &TerrainChoice) -> Vec<(String, String)> {
    let (grid, value) = (&choice.grid, &choice.prototype);
    let both = |prefix: String, suffix: &str| (prefix, suffix.to_owned());
    let named = |id: &str, long: &str| {
        let mut variants = vec![
            both(format!("{grid} / {id}{long}"), ""),
            both(format!("{id}{long}"), ""),
            both(format!("{id}: "), ""),
        ];
        let chars: Vec<char> = id.chars().collect();
        if chars.len() > 16 {
            let head: String = chars[..8].iter().collect();
            let tail: String = chars[chars.len() - 6..].iter().collect();
            variants.push(both(format!("{head}...{tail}: "), ""));
        }
        variants
    };
    match terrain_name(world, grid, value) {
        TerrainName::Terrain(id) if id == value => {
            vec![both(format!("{grid} / "), ""), both(String::new(), "")]
        }
        TerrainName::Terrain(id) => {
            let mut variants = named(id, "");
            variants[0] = both(format!("{grid} / {id} ("), ")");
            variants[1] = both(format!("{id} ("), ")");
            variants
        }
        TerrainName::Variant(id) => named(id, " variant: "),
        TerrainName::Unnamed => vec![
            both(format!("{grid} / "), " (no terrain)"),
            both(String::new(), " (no terrain)"),
            both(format!("{grid} / "), ""),
            both(String::new(), ""),
        ],
        TerrainName::Ungoverned => vec![both(format!("{grid} / "), ""), both(String::new(), "")],
    }
}

/// The ground grids whose Terrain palette has an Empty row: those whose
/// `editing.terrain` entry grants erasing (`erase: true`,
/// `decisions/0014-erase.md`), in the palette's grid order.
pub fn erase_palette(catalog: &PreviewCatalog) -> Vec<&str> {
    let editing = catalog.editing();
    editing
        .terrain
        .keys()
        .filter(|grid| editing.terrain_erase.contains(*grid))
        .map(String::as_str)
        .take(MAX_CHOICES)
        .collect()
}

/// Whether ground grid `grid` is the terrain layer of `world`'s profile
/// transitions: where matching by terrain applies
/// (`decisions/0016-by-terrain.md`).
pub fn is_terrain_layer(world: &World, grid: &str) -> bool {
    terrain_layer(world) == Some(grid)
}

/// The ground grid that is the terrain layer of `world`'s profile
/// transitions, if the profile has transitions.
pub fn terrain_layer(world: &World) -> Option<&str> {
    let profile = world.profile();
    let transitions = profile.transitions.as_deref()?;
    profile
        .ground_layers
        .get(transitions.terrain_layer())
        .map(String::as_str)
}

/// Whether ground grid `grid` is one that `world`'s profile transitions
/// draw into (and not their terrain layer): every value stored there is a
/// hand-placed override, so erasing it clears the override.
pub fn is_transition_output(world: &World, grid: &str) -> bool {
    let profile = world.profile();
    let Some(transitions) = profile.transitions.as_deref() else {
        return false;
    };
    let Some(index) = profile.ground_layers.iter().position(|g| g == grid) else {
        return false;
    };
    index != transitions.terrain_layer()
        && transitions
            .transitions()
            .iter()
            .any(|transition| transition.layer() == index)
}

/// The words of the Empty row of grid `grid`: "Clear override" on a grid
/// transitions draw into ([`is_transition_output`]), else "Empty".
pub fn erase_words(world: &World, grid: &str) -> &'static str {
    if is_transition_output(world, grid) {
        "Clear override"
    } else {
        "Empty"
    }
}

/// The Terrain-mode palette row that erases grid `grid` in full: the grid,
/// then [`erase_words`], as "floor / Empty" or "edge / Clear override".
pub fn erase_label(world: &World, grid: &str) -> String {
    format!("{grid} / {}", erase_words(world, grid))
}

/// The facing a newly chosen prototype starts with (ADR 0022): the
/// grant's default for the facing field when the member offers it, else
/// the member's first value; `None` without a `facing` member.
fn initial_facing<'a>(catalog: &'a PreviewCatalog, proto: &str) -> Option<&'a str> {
    let member = catalog.facing(proto)?;
    let default = catalog
        .editing()
        .objects
        .get(proto)
        .and_then(|grant| {
            grant
                .defaults
                .iter()
                .find(|(name, _)| *name == member.field)
        })
        .and_then(|(_, value)| serde_json::from_str::<String>(value).ok());
    // Borrowed from the member, so it lives as long as the catalog.
    let offered = |value: &str| {
        member
            .resources
            .keys()
            .chain(&member.order)
            .find(|offered| offered.as_str() == value)
            .map(String::as_str)
    };
    default
        .as_deref()
        .and_then(offered)
        .or_else(|| member.cycle().first().copied())
}

/// The prototypes `editing.objects` lets the author place, sorted by
/// prototype id. Only explicit grants appear.
pub fn object_palette(catalog: &PreviewCatalog) -> Vec<&str> {
    catalog
        .editing()
        .objects
        .keys()
        .map(String::as_str)
        .take(MAX_CHOICES)
        .collect()
}

/// Most UTF-8 bytes the Place palette filter holds.
pub const MAX_FILTER_BYTES: usize = 64;

/// Whether the palette filter `filter` keeps `prototype`: its id contains
/// the filter text, ignoring case. Both sides are folded one character at a
/// time with Unicode's full lowercase mapping (`char::to_lowercase`), with
/// no locale tailoring, no context (capital sigma always becomes `σ`, never
/// final `ς`) and no normalization, so precomposed and decomposed accents do
/// not match each other. An empty filter keeps everything.
pub fn palette_matches(prototype: &str, filter: &str) -> bool {
    let fold = |text: &str| {
        text.chars()
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    fold(prototype).contains(&fold(filter))
}

#[derive(Clone, Debug)]
enum DraftKind {
    Field(String),
    Move,
    /// The selected object's sub-layer, applied as [`Action::SetSubLayer`].
    SubLayer,
    /// The Place palette filter. Local view state only: it is bound to no
    /// selection or World revision and never becomes an action.
    Filter,
    /// The display name of `zone`, applied as [`Action::RenameZone`]
    /// against source revision `expected`.
    ZoneName {
        plane: String,
        zone: String,
        expected: [u8; 32],
    },
    /// A new zone under `parent`: its id, then optionally a space and its
    /// display name, applied as [`Action::CreateZone`].
    ZoneCreate {
        plane: String,
        parent: Option<String>,
        expected: [u8; 32],
    },
    /// The id of a new anchor on plane tile `at` of the active view,
    /// applied as [`Action::CreateAnchor`].
    AnchorCreate {
        plane: String,
        at: [i64; 2],
        expected: [u8; 32],
    },
    /// A portal target typed as `layer x y` (the object's own plane `own`)
    /// or `plane layer x y`, for object `uid`, applied as
    /// [`Action::SetPortal`].
    PortalLocation {
        uid: String,
        own: String,
        expected: [u8; 32],
    },
}

/// Which portal step is open for the selected object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PortalStep {
    /// The list of anchors the portal may target.
    Anchors,
    /// The next click on a tile of the view becomes the target.
    PickTile,
}

/// An open portal step: for which object and source revision.
#[derive(Clone, Debug)]
struct OpenPortalStep {
    uid: String,
    expected: [u8; 32],
    step: PortalStep,
}

/// Most bytes a typed portal location holds: a plane id and three numbers.
const MAX_PORTAL_LOCATION_BYTES: usize = 128 + 3 * 21;
/// The largest plane coordinate World accepts: 2^53 - 1.
const MAX_SAFE_COORDINATE: i64 = (1 << 53) - 1;

/// Most bytes a zone name draft holds: 256 characters of up to four bytes.
const MAX_ZONE_NAME_BYTES: usize = 4 * MAX_ZONE_NAME_CHARACTERS;
/// Most bytes a new-zone draft holds: an id, a space and a name.
const MAX_ZONE_CREATE_BYTES: usize = 128 + 1 + MAX_ZONE_NAME_BYTES;
/// Most characters of a zone display name (FORMAT.md section 8).
pub const MAX_ZONE_NAME_CHARACTERS: usize = 256;
/// Most bytes a new-anchor draft holds: a World identifier.
const MAX_ANCHOR_ID_BYTES: usize = 128;

/// Which zone draft is open, for the hint shown with it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ZoneDraft {
    Name,
    Create,
}
#[derive(Clone, Debug)]
struct Draft {
    /// The selection and revision a field or move draft was begun for;
    /// `None` for the palette filter.
    stamp: Option<SnapshotStamp>,
    kind: DraftKind,
    /// The text the draft opened with: the stored value it edits.
    opened: String,
    input: FieldInput,
}

/// An open draft kept aside while its action is dispatched
/// ([`ToolState::keep_draft`]).
#[derive(Clone, Debug)]
pub struct KeptDraft(Draft);

#[derive(Clone, Debug, Default)]
pub struct ToolState {
    mode: ToolMode,
    terrain: Option<TerrainChoice>,
    /// The grid whose Empty row is chosen: the brush, Fill, Replace and
    /// Road erase it (`proto: null`). Exclusive with `terrain` and
    /// `scatter`, like they are with each other.
    erase: Option<String>,
    /// The Match by terrain toggle of Terrain mode, kept across modes; on
    /// by default. It applies only on the profile's transitions terrain
    /// layer ([`ToolState::by_terrain_in`]).
    match_terrain: MatchTerrain,
    placement: Option<String>,
    /// Whether Place mode's Erase objects row is chosen: a press-drag then
    /// erases the objects under the brush (one `remove_objects` per
    /// stroke) instead of a click placing. Exclusive with a stamp or copy;
    /// the chosen prototype stays chosen for when a prototype row is
    /// chosen again. Kept across modes like the prototype.
    erase_objects: bool,
    /// The running area erase of Place mode; never together with `stroke`
    /// or `line`.
    area_erase: Option<AreaErase>,
    /// What Place mode's object scatter brush scatters, while one is chosen:
    /// a press-drag then scatters it. Exclusive with a stamp, a copy and
    /// Erase objects, as they are with each other.
    object_scatter: Option<ScatterChoice>,
    /// The running object scatter of Place mode; never together with
    /// another gesture.
    scatter_brush: Option<ScatterBrush>,
    /// The catalog stamp Place mode puts down instead of the chosen
    /// prototype, while one is chosen; choosing a prototype ends it. Kept
    /// across modes like the prototype.
    stamp: Option<String>,
    /// How the chosen stamp is turned and mirrored (R and M); back to the
    /// catalog layout when another stamp is chosen.
    stamp_turn: crate::stamps::StampTurn,
    /// The facing the next placement of the chosen prototype gets, while
    /// that prototype has a catalog `facing` member (ADR 0022), once R has
    /// turned it; `None` until then, and when another prototype is chosen.
    facing: Option<String>,
    /// The look the next placement of the chosen prototype gets, for a
    /// prototype with variants (ADR 0025): a mix, one variant, or `None`
    /// for its mix `default`. Back to `None` when another is chosen.
    look: Option<VariantChoice>,
    /// The object whose list of looks the inspector shows open.
    look_list: Option<String>,
    /// A copy captured from the map, put down instead of the chosen
    /// prototype like a catalog stamp: the session clipboard. Choosing a
    /// prototype or a catalog stamp ends it, and a new copy replaces it.
    copy: Option<crate::capture::CapturedCopy>,
    /// Copy area in Place mode, armed or being dragged; a mode change or an
    /// open portal step ends it.
    capture: Option<crate::capture::CaptureGesture>,
    /// The palette filter's committed text while it is not focused. While it
    /// is focused, the focused draft holds the text.
    filter: String,
    draft: Option<Draft>,
    next_draft: u64,
    brush: Brush,
    stroke: Option<Stroke>,
    /// The running Ramp or Cliff gesture of Sculpt mode; never together
    /// with `stroke`.
    line: Option<LineStroke>,
    /// The side a cliff drops on, seen from the press looking toward the
    /// release; kept across modes like the tool.
    cliff_drop: CliffDrop,
    /// The catalog palette the brush scatters instead of one terrain; a
    /// terrain choice and a palette choice exclude each other.
    scatter: Option<String>,
    /// What a press does in Terrain mode; kept across modes like the brush.
    terrain_rule: TerrainRule,
    /// The road style the Road rule draws instead of the chosen terrain or
    /// palette (`editing.road_styles`): its name and grid. Exclusive with
    /// `terrain`, `scatter` and `erase`; another rule ends it.
    road_style: Option<RoadStyleChoice>,
    /// The road being drawn with the Road rule. A rebuilt frame keeps it
    /// (its points are tiles, not pixels); a mode or rule change, or a
    /// terrain or palette of another grid, ends it.
    road: Option<Road>,
    zone: Option<ZoneChoice>,
    /// Whether the zone overlay shows outside Zone mode.
    show_zones: bool,
    /// Whether the height tint shows, in every mode.
    show_heights: bool,
    /// The chosen zone's parent choices while they are listed, computed
    /// when the list opens and again when the definitions change.
    parent_choices: Option<ParentChoices>,
    /// The anchor chosen in Anchor mode's list.
    anchor: Option<String>,
    /// The open portal step of the selected object, if any.
    portal: Option<OpenPortalStep>,
    /// Sculpt mode's tool and step, kept across modes.
    sculpt: SculptTool,
    sculpt_step: SculptStep,
    /// While in Sculpt mode: whether the height tint showed before it was
    /// entered, put back when it is left.
    heights_before_sculpt: Option<bool>,
    /// The Keep walkable toggle of Sculpt mode and Grade road, kept across
    /// modes; on by default.
    keep_walkable: KeepWalkable,
}

/// What the object scatter brush scatters, and how densely.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScatterChoice {
    /// The catalog scatter (`editing.scatters`), or `None` for the chosen
    /// prototype with its chosen look.
    pub preset: Option<String>,
    /// As [`ObjectScatter::density`] and [`ObjectScatter::distance`]; a
    /// catalog scatter's own until changed.
    pub density: u16,
    pub distance: u16,
}

/// The densities the sidebar steps through, in tiles of a thousand.
pub const SCATTER_DENSITIES: [u16; 12] = [5, 10, 20, 50, 100, 150, 200, 300, 400, 500, 750, 1000];
/// The density and distance a prototype chosen for the first time starts at.
const SCATTER_START: (u16, u16) = (200, 2);

/// A chosen road style: its name and the ground grid it paints.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoadStyleChoice {
    pub name: String,
    pub grid: String,
}

/// The Keep walkable toggle: on unless turned off.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct KeepWalkable(bool);
impl Default for KeepWalkable {
    fn default() -> Self {
        Self(true)
    }
}

/// The low side of the next cliff: the left by default.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct CliffDrop(Side);
impl Default for CliffDrop {
    fn default() -> Self {
        Self(Side::Left)
    }
}

/// The Match by terrain toggle: on unless turned off.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct MatchTerrain(bool);
impl Default for MatchTerrain {
    fn default() -> Self {
        Self(true)
    }
}

/// One of [`SCULPT_STEPS`]; the first by default.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SculptStep(u16);
impl Default for SculptStep {
    fn default() -> Self {
        Self(SCULPT_STEPS[0])
    }
}

/// The zones that may become the chosen zone's parent: the first
/// [`MAX_CHOICES`] in id order, and how many there are in all.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ParentChoices {
    pub zones: Vec<String>,
    pub total: usize,
}
impl ParentChoices {
    fn of(world: &World, catalog: &PreviewCatalog, zone: &str) -> Self {
        let (plane, _, _) = catalog.view();
        let all = world
            .planes()
            .get(plane)
            .map_or_else(Vec::new, |plane| crate::zones::parent_choices(plane, zone));
        Self {
            total: all.len(),
            zones: all
                .into_iter()
                .take(MAX_CHOICES)
                .map(str::to_owned)
                .collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ToolError(pub &'static str);
impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for ToolError {}
impl From<ToolError> for String {
    fn from(error: ToolError) -> Self {
        error.0.to_owned()
    }
}

/// Why Enter prepares nothing for a road of one point.
pub const ROAD_NEEDS_TWO: &str = "A road needs two points: click the next one, or Esc to drop it";

impl ToolState {
    pub fn mode(&self) -> ToolMode {
        self.mode
    }
    /// Switching tools ends any draft. Leaving Place mode also clears the
    /// palette filter, so Place always opens with the whole palette.
    /// Entering Sculpt mode shows the height tint; leaving it puts the
    /// tint back as it was before, whatever H did in between.
    pub fn set_mode(&mut self, mode: ToolMode) {
        self.cancel();
        // Copy area is Place mode's own; the copy stays chosen, like a
        // catalog stamp.
        self.capture = None;
        // Terrain mode's own key keeps the road: nothing it depends on
        // changes.
        if mode != self.mode {
            self.road = None;
        }
        self.parent_choices = None;
        if mode != ToolMode::Place {
            self.filter.clear();
        }
        if mode == ToolMode::Sculpt && self.mode != ToolMode::Sculpt {
            self.heights_before_sculpt = Some(self.show_heights);
            self.show_heights = true;
        } else if mode != ToolMode::Sculpt
            && let Some(before) = self.heights_before_sculpt.take()
        {
            self.show_heights = before;
        }
        self.mode = mode;
    }
    pub fn sculpt_tool(&self) -> SculptTool {
        self.sculpt
    }
    /// Choose Sculpt mode's tool. A running Ramp or Cliff gesture belongs
    /// to the tool it began with, so choosing another ends it; a running
    /// brush stroke keeps the target fixed at its press.
    pub fn set_sculpt_tool(&mut self, tool: SculptTool) {
        if tool != self.sculpt {
            self.line = None;
        }
        self.sculpt = tool;
    }
    /// How far one stroke raises or lowers: one of [`SCULPT_STEPS`].
    pub fn sculpt_step(&self) -> u16 {
        self.sculpt_step.0
    }
    /// Choose the step; only [`SCULPT_STEPS`] are offered.
    pub fn set_sculpt_step(&mut self, step: u16) -> Result<(), ToolError> {
        if !SCULPT_STEPS.contains(&step) {
            return Err(ToolError("Sculpt steps are 1 and 8"));
        }
        self.sculpt_step = SculptStep(step);
        Ok(())
    }
    /// The signed amount a raise or lower stroke records: the step,
    /// negative to lower (and for the other tools, which record a target,
    /// a kernel or two heights instead, the step).
    pub fn sculpt_amount(&self) -> i32 {
        let step = i32::from(self.sculpt_step.0);
        match self.sculpt {
            SculptTool::Raise
            | SculptTool::Flatten
            | SculptTool::Smooth
            | SculptTool::Ramp
            | SculptTool::Cliff => step,
            SculptTool::Lower => -step,
        }
    }
    /// The side the next cliff drops on, seen from the press looking
    /// toward the release ([`Side`]); the left by default.
    pub fn cliff_drop(&self) -> Side {
        self.cliff_drop.0
    }
    /// Switch the side the next cliff drops on (I). A running gesture
    /// keeps the side it began with.
    pub fn toggle_cliff_drop(&mut self) -> Side {
        self.cliff_drop = CliffDrop(crate::line_stroke::other_side(self.cliff_drop.0));
        self.cliff_drop.0
    }
    /// The Keep walkable toggle as set, on by default. It applies only
    /// where the profile has movement limits ([`Self::walkable_in`]).
    pub fn keep_walkable(&self) -> bool {
        self.keep_walkable.0
    }
    pub fn set_keep_walkable(&mut self, on: bool) {
        self.keep_walkable = KeepWalkable(on);
    }
    /// Whether a height edit made now in `world` keeps it walkable (its
    /// action's `walkable`): the toggle is on and the profile has
    /// `movement`, without which there is no step to keep.
    pub fn walkable_in(&self, world: &World) -> bool {
        self.keep_walkable.0 && world.profile().movement.is_some()
    }
    /// The Match by terrain toggle as set, on by default. It applies only
    /// on the profile's transitions terrain layer ([`Self::by_terrain_in`]).
    pub fn match_terrain(&self) -> bool {
        self.match_terrain.0
    }
    pub fn set_match_terrain(&mut self, on: bool) {
        self.match_terrain = MatchTerrain(on);
    }
    /// The grid the chosen terrain value, Empty row or road style writes,
    /// if one is chosen: the grid Match by terrain is judged on. A scatter
    /// palette has none: a scatter never matches by terrain. A road style
    /// does, palette or not: `draw_road` takes `by_terrain` whatever it
    /// paints.
    pub fn terrain_grid(&self) -> Option<&str> {
        self.terrain
            .as_ref()
            .map(|choice| choice.grid.as_str())
            .or(self.erase.as_deref())
            .or(self.road_style.as_ref().map(|style| style.grid.as_str()))
    }
    /// Whether Terrain mode offers the Match by terrain toggle in `world`:
    /// the chosen terrain value or Empty row is of the profile's
    /// transitions terrain layer.
    pub fn match_terrain_offered(&self, world: &World) -> bool {
        self.terrain_grid()
            .is_some_and(|grid| is_terrain_layer(world, grid))
    }
    /// Whether a terrain edit of grid `grid` made now in `world` matches by
    /// terrain (its action's `by_terrain`): the toggle is on and `grid` is
    /// the profile's transitions terrain layer, without which there is no
    /// terrain to match.
    pub fn by_terrain_in(&self, world: &World, grid: &str) -> bool {
        self.match_terrain.0 && is_terrain_layer(world, grid)
    }
    pub fn brush(&self) -> Brush {
        self.brush
    }
    /// A running stroke keeps the brush it began with.
    pub fn set_brush(&mut self, brush: Brush) {
        self.brush = brush.resized(0);
    }
    pub fn terrain_rule(&self) -> TerrainRule {
        self.terrain_rule
    }
    /// Choose what a press does in Terrain mode. A running stroke ends: it
    /// was begun under the other rule. So does a road, when the rule
    /// changes.
    pub fn set_terrain_rule(&mut self, rule: TerrainRule) {
        self.stroke = None;
        self.line = None;
        if rule != self.terrain_rule {
            self.road = None;
        }
        // A road style is the Road rule's own: its row is listed only
        // there, so no other rule keeps it chosen out of sight.
        if rule != TerrainRule::Road {
            self.road_style = None;
        }
        self.terrain_rule = rule;
    }
    /// Whether a press in the view fills or replaces rather than paints:
    /// Terrain mode with the Fill or Replace rule.
    pub fn filling(&self) -> bool {
        self.mode == ToolMode::Terrain
            && matches!(self.terrain_rule, TerrainRule::Fill | TerrainRule::Replace)
    }
    /// Whether a click in the view adds a road point: Terrain mode with the
    /// Road rule.
    pub fn drawing_road(&self) -> bool {
        self.mode == ToolMode::Terrain && self.terrain_rule == TerrainRule::Road
    }
    pub fn zone_choice(&self) -> Option<&ZoneChoice> {
        self.zone.as_ref()
    }
    /// Choose what the zone brush paints: a zone of the view's plane, or
    /// the default zone. Painting itself still needs the catalog grant.
    pub fn choose_zone(
        &mut self,
        world: &World,
        catalog: &PreviewCatalog,
        choice: ZoneChoice,
    ) -> Result<(), ToolError> {
        if let ZoneChoice::Zone(zone) = &choice
            && !zone_palette(world, catalog).contains(&zone.as_str())
        {
            return Err(ToolError("The zone is not defined in this plane"));
        }
        if self.zone.as_ref() != Some(&choice) {
            // A zone draft and the parent list belong to the zone they were
            // opened for; another choice ends them.
            self.parent_choices = None;
            self.retire_zone_draft();
        }
        self.zone = Some(choice);
        Ok(())
    }
    /// Keep the zone state true to the shown World after it changed: a
    /// chosen zone that is no longer defined is no longer chosen (and its
    /// draft and parent list end), and an open parent list is computed
    /// again from the current definitions.
    pub fn revalidate_zones(&mut self, world: &World, catalog: &PreviewCatalog) {
        if let Some(ZoneChoice::Zone(zone)) = &self.zone
            && !zone_palette(world, catalog).contains(&zone.as_str())
        {
            self.zone = None;
            self.parent_choices = None;
            self.retire_zone_draft();
        }
        if self.parent_choices.is_some()
            && let Some(ZoneChoice::Zone(zone)) = &self.zone
        {
            self.parent_choices = Some(ParentChoices::of(world, catalog, zone));
        }
    }
    /// End an open zone-name or new-zone draft; other drafts stay.
    fn retire_zone_draft(&mut self) {
        if self.zone_draft().is_some() {
            self.draft = None;
        }
    }
    /// Whether the chosen zone's parent choices are listed.
    pub fn parent_choices_open(&self) -> bool {
        self.parent_choices.is_some()
    }
    /// The listed parent choices, when the list is open.
    pub fn parent_choices(&self) -> Option<&ParentChoices> {
        self.parent_choices.as_ref()
    }
    /// List or hide the chosen zone's parent choices. Needs zone management
    /// and a chosen zone; choosing another zone hides them again.
    pub fn toggle_parent_choices(
        &mut self,
        world: &World,
        catalog: &PreviewCatalog,
    ) -> Result<bool, ToolError> {
        let zone = self.managed_zone(world, catalog)?;
        self.parent_choices = if self.parent_choices.is_some() {
            None
        } else {
            Some(ParentChoices::of(world, catalog, &zone))
        };
        Ok(self.parent_choices.is_some())
    }
    /// The chosen zone, when it is a zone of the active view's plane and
    /// zone management is granted.
    fn managed_zone(&self, world: &World, catalog: &PreviewCatalog) -> Result<String, ToolError> {
        if !catalog.editing().zones.manage {
            return Err(ToolError(
                "The catalog does not allow managing zones (editing.zones.manage)",
            ));
        }
        match &self.zone {
            Some(ZoneChoice::Zone(zone))
                if zone_palette(world, catalog).contains(&zone.as_str()) =>
            {
                Ok(zone.clone())
            }
            Some(ZoneChoice::Zone(_)) => Err(ToolError("The chosen zone is no longer defined")),
            _ => Err(ToolError("Choose a zone in the zone list first")),
        }
    }
    /// Begin editing the chosen zone's display name, starting from its
    /// current name (empty when it has none). Applying sends an empty draft as
    /// no name.
    pub fn begin_zone_name(
        &mut self,
        world: &World,
        catalog: &PreviewCatalog,
        expected: [u8; 32],
        paused: bool,
    ) -> Result<(), ToolError> {
        available(paused)?;
        let zone = self.managed_zone(world, catalog)?;
        let (plane, _, _) = catalog.view();
        let name = world
            .planes()
            .get(plane)
            .and_then(|plane| plane.zones.get(&zone))
            .and_then(|zone| zone.name.clone())
            .unwrap_or_default();
        let input = self.new_draft_input(name, MAX_ZONE_NAME_BYTES)?;
        self.retire_draft();
        self.draft = Some(Draft {
            stamp: None,
            kind: DraftKind::ZoneName {
                plane: plane.into(),
                zone,
                expected,
            },
            opened: input.text().to_owned(),
            input,
        });
        Ok(())
    }
    /// Begin typing a new zone under `parent` (`None`: at the top level).
    /// `parent` must be a zone of the plane.
    pub fn begin_zone_create(
        &mut self,
        world: &World,
        catalog: &PreviewCatalog,
        parent: Option<String>,
        expected: [u8; 32],
        paused: bool,
    ) -> Result<(), ToolError> {
        available(paused)?;
        if !catalog.editing().zones.manage {
            return Err(ToolError(
                "The catalog does not allow managing zones (editing.zones.manage)",
            ));
        }
        if let Some(parent) = &parent
            && !zone_palette(world, catalog).contains(&parent.as_str())
        {
            return Err(ToolError("The parent zone is not defined in this plane"));
        }
        let (plane, _, _) = catalog.view();
        let input = self.new_draft_input(String::new(), MAX_ZONE_CREATE_BYTES)?;
        self.retire_draft();
        self.draft = Some(Draft {
            stamp: None,
            kind: DraftKind::ZoneCreate {
                plane: plane.into(),
                parent,
                expected,
            },
            opened: input.text().to_owned(),
            input,
        });
        Ok(())
    }
    /// The zone an open zone draft is for: the zone a name draft renames,
    /// or the parent a new zone goes under (`None`: the top level).
    pub fn zone_draft_target(&self) -> Option<(ZoneDraft, Option<&str>)> {
        match self.draft.as_ref().map(|draft| &draft.kind) {
            Some(DraftKind::ZoneName { zone, .. }) => Some((ZoneDraft::Name, Some(zone))),
            Some(DraftKind::ZoneCreate { parent, .. }) => {
                Some((ZoneDraft::Create, parent.as_deref()))
            }
            _ => None,
        }
    }
    /// Which zone draft is open, if one is.
    pub fn zone_draft(&self) -> Option<ZoneDraft> {
        match self.draft.as_ref().map(|draft| &draft.kind) {
            Some(DraftKind::ZoneName { .. }) => Some(ZoneDraft::Name),
            Some(DraftKind::ZoneCreate { .. }) => Some(ZoneDraft::Create),
            _ => None,
        }
    }
    /// The action of the open zone draft. A name draft gives
    /// [`Action::RenameZone`] (empty: no name); a new-zone draft is the id,
    /// then optionally one space and the display name, and gives
    /// [`Action::CreateZone`]. Identifier shape, a used id and the name's
    /// length are checked here so the draft stays open to fix them; the
    /// session checks them again.
    pub fn zone_action(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        let draft = self.draft.as_ref().ok_or(ToolError("No input draft"))?;
        if draft.input.is_composing() {
            return Err(ToolError("Finish or cancel composition before applying"));
        }
        let text = draft.input.text();
        let checked_name = |name: &str| {
            if name.chars().count() > MAX_ZONE_NAME_CHARACTERS {
                Err(ToolError(
                    "A zone's display name has at most 256 characters",
                ))
            } else {
                Ok((!name.is_empty()).then(|| name.to_owned()))
            }
        };
        match &draft.kind {
            DraftKind::ZoneName {
                plane,
                zone,
                expected,
            } => Ok(Action::RenameZone {
                plane: plane.clone(),
                zone: zone.clone(),
                name: checked_name(text)?,
                expected: *expected,
            }),
            DraftKind::ZoneCreate {
                plane,
                parent,
                expected,
            } => {
                // The name part is trimmed, and only whitespace is no
                // name. (A name draft keeps its text exactly, like every
                // field draft.)
                let (id, name) = text.split_once(' ').unwrap_or((text, ""));
                let name = name.trim();
                if id.is_empty() {
                    return Err(ToolError("Type the new zone's id first"));
                }
                if !tilewright_source::is_identifier(id) {
                    return Err(ToolError(
                        "A zone id is 1 to 128 lowercase letters, digits, '_', '.' or '-', starting with a letter or digit",
                    ));
                }
                if world
                    .planes()
                    .get(plane)
                    .is_some_and(|plane| plane.zones.contains_key(id))
                {
                    return Err(ToolError("This plane already has a zone with this id"));
                }
                if catalog.view().0 != plane {
                    return Err(ToolError("The view moved to another plane"));
                }
                Ok(Action::CreateZone {
                    plane: plane.clone(),
                    zone: id.to_owned(),
                    name: checked_name(name)?,
                    parent: parent.clone(),
                    expected: *expected,
                })
            }
            _ => Err(ToolError("No zone draft is open")),
        }
    }
    /// Whether the zone overlay is drawn: always in Zone mode, and in the
    /// other modes only after [`Self::toggle_zones`] turned it on.
    pub fn zones_visible(&self) -> bool {
        self.mode == ToolMode::Zone || self.show_zones
    }
    /// Show or hide the zone overlay outside Zone mode. In Zone mode it is
    /// always shown, so nothing changes there.
    pub fn toggle_zones(&mut self) -> Result<bool, ToolError> {
        if self.mode == ToolMode::Zone {
            return Err(ToolError("Zones always show in Zone mode"));
        }
        self.show_zones = !self.show_zones;
        Ok(self.show_zones)
    }
    /// Whether the height tint is drawn: in every mode, after
    /// [`Self::toggle_heights`] turned it on. Off by default.
    pub fn heights_visible(&self) -> bool {
        self.show_heights
    }
    /// Show or hide the height tint; returns whether it now shows.
    pub fn toggle_heights(&mut self) -> bool {
        self.show_heights = !self.show_heights;
        self.show_heights
    }
    /// Whether anchor and portal badges are drawn: always in Anchor mode,
    /// and in the other modes whenever the zone overlay shows (Zone mode,
    /// or after [`Self::toggle_zones`]).
    pub fn badges_visible(&self) -> bool {
        self.mode == ToolMode::Anchor || self.zones_visible()
    }
    pub fn anchor_choice(&self) -> Option<&str> {
        self.anchor.as_deref()
    }
    /// Choose an anchor of the active view's plane in the anchor list.
    /// Editing it still needs the catalog grant.
    pub fn choose_anchor(
        &mut self,
        world: &World,
        catalog: &PreviewCatalog,
        anchor: &str,
    ) -> Result<(), ToolError> {
        if !defined_anchor(world, catalog, anchor) {
            return Err(ToolError("The anchor is not defined in this plane"));
        }
        self.anchor = Some(anchor.to_owned());
        Ok(())
    }
    /// Keep the anchor state true to the shown World after it changed: a
    /// chosen anchor that is no longer defined is no longer chosen.
    pub fn revalidate_anchors(&mut self, world: &World, catalog: &PreviewCatalog) {
        if self
            .anchor
            .as_deref()
            .is_some_and(|anchor| !defined_anchor(world, catalog, anchor))
        {
            self.anchor = None;
        }
    }
    /// Begin typing the id of a new anchor on the selected tile, which must
    /// be a tile of the active view. Needs `editing.anchors.edit`.
    pub fn begin_anchor_create(
        &mut self,
        catalog: &PreviewCatalog,
        selection: Option<&SelectionKey>,
        expected: [u8; 32],
        paused: bool,
    ) -> Result<(), ToolError> {
        available(paused)?;
        let at = anchor_target(catalog, selection)?;
        let input = self.new_draft_input(String::new(), MAX_ANCHOR_ID_BYTES)?;
        self.retire_draft();
        self.draft = Some(Draft {
            stamp: None,
            kind: DraftKind::AnchorCreate {
                plane: catalog.view().0.into(),
                at,
                expected,
            },
            opened: input.text().to_owned(),
            input,
        });
        Ok(())
    }
    /// The tile an open new-anchor draft is for.
    pub fn anchor_draft(&self) -> Option<[i64; 2]> {
        match self.draft.as_ref().map(|draft| &draft.kind) {
            Some(DraftKind::AnchorCreate { at, .. }) => Some(*at),
            _ => None,
        }
    }
    /// The action of the open new-anchor draft. The id's shape
    /// and whether the plane uses it already are checked here so the draft
    /// stays open to fix them; the session checks them again.
    pub fn anchor_action(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        let draft = self.draft.as_ref().ok_or(ToolError("No input draft"))?;
        if draft.input.is_composing() {
            return Err(ToolError("Finish or cancel composition before applying"));
        }
        let DraftKind::AnchorCreate {
            plane,
            at: [x, y],
            expected,
        } = &draft.kind
        else {
            return Err(ToolError("No new-anchor draft is open"));
        };
        let id = draft.input.text();
        if id.is_empty() {
            return Err(ToolError("Type the new anchor's id first"));
        }
        if !tilewright_source::is_identifier(id) {
            return Err(ToolError(
                "An anchor id is 1 to 128 lowercase letters, digits, '_', '.' or '-', starting with a letter or digit",
            ));
        }
        if world
            .planes()
            .get(plane)
            .is_some_and(|source| source.anchors.contains_key(id))
        {
            return Err(ToolError("This plane already has an anchor with this id"));
        }
        if catalog.view().0 != plane {
            return Err(ToolError("The view moved to another plane"));
        }
        Ok(Action::CreateAnchor {
            plane: plane.clone(),
            anchor: id.to_owned(),
            x: *x,
            y: *y,
            expected: *expected,
        })
    }
    /// Move the chosen anchor to the selected tile. The anchor must be on a
    /// tile of the active view, and the selected tile another one.
    pub fn move_anchor_action(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
        selection: Option<&SelectionKey>,
        expected: [u8; 32],
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        let (anchor, current) = self.editable_anchor(world, catalog)?;
        let (plane, _, _) = catalog.view();
        if !catalog.tile_in_active_view(plane, current.layer, current.at[0], current.at[1]) {
            return Err(ToolError(
                "Only an anchor on a tile of the view can be moved",
            ));
        }
        let [x, y] = anchor_target(catalog, selection)?;
        if current.at == [x, y] {
            return Err(ToolError(
                "The anchor is already on the selected tile: select its new tile",
            ));
        }
        Ok(Action::MoveAnchor {
            plane: plane.into(),
            anchor,
            x,
            y,
            expected,
        })
    }
    /// Delete the chosen anchor. The session refuses it while a portal
    /// names it, with the objects listed.
    pub fn delete_anchor_action(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
        expected: [u8; 32],
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        let (anchor, _) = self.editable_anchor(world, catalog)?;
        Ok(Action::DeleteAnchor {
            plane: catalog.view().0.into(),
            anchor,
            expected,
        })
    }
    /// The chosen anchor and its place, when anchor editing is granted.
    fn editable_anchor(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
    ) -> Result<(String, tilewright_source::Anchor), ToolError> {
        if !catalog.editing().anchors.edit {
            return Err(ToolError(
                "The catalog does not allow editing anchors (editing.anchors.edit)",
            ));
        }
        let anchor = self
            .anchor
            .as_ref()
            .ok_or(ToolError("Choose an anchor in the anchor list first"))?;
        let current = world
            .planes()
            .get(catalog.view().0)
            .and_then(|source| source.anchors.get(anchor))
            .ok_or(ToolError("The chosen anchor is no longer defined"))?;
        Ok((anchor.clone(), *current))
    }
    /// The open portal step and the object it is for.
    pub fn portal_step(&self) -> Option<(&str, PortalStep)> {
        self.portal
            .as_ref()
            .map(|open| (open.uid.as_str(), open.step))
    }
    /// Whether the next click on the view picks a portal target.
    pub fn portal_picking(&self) -> bool {
        matches!(self.portal_step(), Some((_, PortalStep::PickTile)))
    }
    /// End an open portal step; whether one was open.
    pub fn retire_portal(&mut self) -> bool {
        self.portal.take().is_some()
    }
    /// Open `step` for the selected object, or close it when it is the one
    /// already open. Opening ends any text draft, and a draft or another
    /// step opened later ends this one. Needs the object's `portal` grant.
    pub fn toggle_portal_step(
        &mut self,
        world: &World,
        catalog: &PreviewCatalog,
        selection: Option<&SelectionKey>,
        step: PortalStep,
        expected: [u8; 32],
        paused: bool,
    ) -> Result<bool, ToolError> {
        available(paused)?;
        let uid = portal_object(world, catalog, selection)?;
        if self
            .portal
            .as_ref()
            .is_some_and(|open| open.uid == uid && open.step == step)
        {
            self.portal = None;
            return Ok(false);
        }
        self.retire_draft();
        // The next press picks for the portal, so Copy area ends.
        self.capture = None;
        self.portal = Some(OpenPortalStep {
            uid: uid.to_owned(),
            expected,
            step,
        });
        Ok(true)
    }
    /// The open step's object, when it is still the selected object and
    /// still granted, and the step is `step`.
    fn open_portal(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
        selection: Option<&SelectionKey>,
        step: PortalStep,
    ) -> Result<&OpenPortalStep, ToolError> {
        let open = self
            .portal
            .as_ref()
            .filter(|open| open.step == step)
            .ok_or(match step {
                PortalStep::Anchors => ToolError("Open the anchor list of the portal first"),
                PortalStep::PickTile => ToolError("Choose Target a tile in view first"),
            })?;
        if portal_object(world, catalog, selection)? != open.uid {
            return Err(ToolError(
                "The portal step is for another object: select it again",
            ));
        }
        Ok(open)
    }
    /// Target anchor `anchor` of plane `plane` from the open anchor list.
    pub fn portal_anchor_action(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
        selection: Option<&SelectionKey>,
        (plane, anchor): (&str, &str),
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        let open = self.open_portal(world, catalog, selection, PortalStep::Anchors)?;
        if !world
            .planes()
            .get(plane)
            .is_some_and(|source| source.anchors.contains_key(anchor))
        {
            return Err(ToolError("The anchor is no longer defined"));
        }
        Ok(Action::SetPortal {
            uid: open.uid.clone(),
            target: Some(crate::PortalTarget::Anchor {
                plane: plane.into(),
                anchor: anchor.into(),
            }),
            expected: open.expected,
        })
    }
    /// Target the picked tile `cell` of the view, on the view's spatial
    /// layer, from the open pick step.
    pub fn portal_pick_action(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
        selection: Option<&SelectionKey>,
        cell: &SelectionKey,
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        let open = self.open_portal(world, catalog, selection, PortalStep::PickTile)?;
        let SelectionKey::Cell {
            plane, layer, x, y, ..
        } = cell
        else {
            return Err(ToolError("Click a tile of the view"));
        };
        if !catalog.tile_in_active_view(plane, *layer, *x, *y) {
            return Err(ToolError("Click a tile of the view"));
        }
        Ok(Action::SetPortal {
            uid: open.uid.clone(),
            target: Some(crate::PortalTarget::Location {
                plane: plane.clone(),
                layer: *layer,
                at: [*x, *y],
            }),
            expected: open.expected,
        })
    }
    /// Clear the selected object's portal.
    pub fn clear_portal_action(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
        selection: Option<&SelectionKey>,
        expected: [u8; 32],
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        let uid = portal_object(world, catalog, selection)?;
        if world
            .object(uid)
            .is_none_or(|object| object.portal.is_none())
        {
            return Err(ToolError("The object has no portal to clear"));
        }
        Ok(Action::SetPortal {
            uid: uid.to_owned(),
            target: None,
            expected,
        })
    }
    /// Begin typing a location target for the selected object's portal.
    pub fn begin_portal_location(
        &mut self,
        world: &World,
        catalog: &PreviewCatalog,
        selection: Option<&SelectionKey>,
        expected: [u8; 32],
        paused: bool,
    ) -> Result<(), ToolError> {
        available(paused)?;
        let uid = portal_object(world, catalog, selection)?.to_owned();
        let own = world
            .object_location(&uid)
            .ok_or(ToolError("The object is no longer in the world"))?
            .plane
            .clone();
        let input = self.new_draft_input(String::new(), MAX_PORTAL_LOCATION_BYTES)?;
        self.retire_draft();
        self.portal = None;
        self.draft = Some(Draft {
            stamp: None,
            kind: DraftKind::PortalLocation { uid, own, expected },
            opened: input.text().to_owned(),
            input,
        });
        Ok(())
    }
    /// The object an open typed-location draft is for.
    pub fn portal_draft(&self) -> Option<&str> {
        match self.draft.as_ref().map(|draft| &draft.kind) {
            Some(DraftKind::PortalLocation { uid, .. }) => Some(uid),
            _ => None,
        }
    }
    /// The action of the open typed-location draft: `layer x y`
    /// on the object's own plane, or `plane layer x y`, separated by spaces
    /// or commas. The plane must exist, the layer must be a 32-bit integer
    /// and the position integers World accepts; an error keeps the draft
    /// open to fix it. The session checks the grant and the plane again.
    pub fn portal_location_action(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
        selection: Option<&SelectionKey>,
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        let draft = self.draft.as_ref().ok_or(ToolError("No input draft"))?;
        if draft.input.is_composing() {
            return Err(ToolError("Finish or cancel composition before applying"));
        }
        let DraftKind::PortalLocation { uid, own, expected } = &draft.kind else {
            return Err(ToolError("No portal location draft is open"));
        };
        if portal_object(world, catalog, selection)? != uid {
            return Err(ToolError(
                "The draft is for another object: select it again",
            ));
        }
        let words: Vec<&str> = draft
            .input
            .text()
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|word| !word.is_empty())
            .collect();
        let (plane, numbers) = match words.as_slice() {
            [layer, x, y] => (own.as_str(), [*layer, *x, *y]),
            [plane, layer, x, y] => (*plane, [*layer, *x, *y]),
            [] => return Err(ToolError("Type layer x y, or plane layer x y")),
            _ => {
                return Err(ToolError(
                    "Type three or four values: layer x y, or plane layer x y",
                ));
            }
        };
        if !world.planes().contains_key(plane) {
            return Err(ToolError("The world has no plane with this id"));
        }
        let layer: i32 = numbers[0]
            .parse()
            .map_err(|_| ToolError("The layer must be a whole number (32-bit)"))?;
        let coordinate = |text: &str| {
            text.parse::<i64>()
                .ok()
                .filter(|value| (-MAX_SAFE_COORDINATE..=MAX_SAFE_COORDINATE).contains(value))
                .ok_or(ToolError(
                    "x and y must be whole numbers within plus or minus 9007199254740991",
                ))
        };
        let at = [coordinate(numbers[1])?, coordinate(numbers[2])?];
        // Leading where it already leads is refused here too, so the
        // draft stays open to fix it.
        let current = world
            .object(uid)
            .and_then(|object| Some(crate::anchors::resolve(own, object.portal.as_ref()?)));
        if current == Some(crate::anchors::Target::Location { plane, layer, at }) {
            return Err(ToolError("The portal already leads there"));
        }
        Ok(Action::SetPortal {
            uid: uid.clone(),
            target: Some(crate::PortalTarget::Location {
                plane: plane.into(),
                layer,
                at,
            }),
            expected: *expected,
        })
    }
    pub fn terrain_choice(&self) -> Option<&TerrainChoice> {
        self.terrain.as_ref()
    }
    pub fn choose_terrain(
        &mut self,
        catalog: &PreviewCatalog,
        grid: &str,
        prototype: &str,
    ) -> Result<(), ToolError> {
        if !terrain_palette(catalog)
            .iter()
            .any(|c| c.grid == grid && c.prototype == prototype)
        {
            return Err(ToolError("Terrain value is not in the explicit palette"));
        }
        self.terrain = Some(TerrainChoice {
            grid: grid.into(),
            prototype: prototype.into(),
        });
        self.scatter = None;
        self.erase = None;
        self.road_style = None;
        self.retire_road_of_other_grid(grid);
        Ok(())
    }
    /// The grid whose Empty row is chosen, if one is.
    pub fn erase_choice(&self) -> Option<&str> {
        self.erase.as_deref()
    }
    /// Choose grid `grid`'s Empty row: the brush, Fill, Replace and Road
    /// then erase it (`proto: null`). The catalog must grant erasing there
    /// ([`erase_palette`]). It replaces a chosen terrain or palette.
    pub fn choose_erase(&mut self, catalog: &PreviewCatalog, grid: &str) -> Result<(), ToolError> {
        if !erase_palette(catalog).contains(&grid) {
            return Err(ToolError(
                "The catalog does not grant erasing this grid (editing.terrain erase)",
            ));
        }
        self.erase = Some(grid.to_owned());
        self.terrain = None;
        self.scatter = None;
        self.road_style = None;
        self.retire_road_of_other_grid(grid);
        Ok(())
    }
    /// What a terrain edit of `grid` writes: the chosen value (`Some`) or,
    /// with the grid's Empty row chosen, the empty value (`None`). Refused
    /// without a choice of that grid that the catalog still offers.
    fn terrain_value(
        &self,
        catalog: &PreviewCatalog,
        grid: &str,
    ) -> Result<Option<String>, ToolError> {
        if let Some(erase) = &self.erase {
            if erase != grid || !erase_palette(catalog).contains(&grid) {
                return Err(ToolError("Erasing is unavailable for this grid"));
            }
            return Ok(None);
        }
        let choice = self
            .terrain
            .as_ref()
            .ok_or(ToolError("Choose an explicit terrain palette value"))?;
        if choice.grid != grid || !terrain_palette(catalog).contains(choice) {
            return Err(ToolError("Terrain choice is unavailable for this grid"));
        }
        Ok(Some(choice.prototype.clone()))
    }
    /// The catalog palette the brush scatters, when one is chosen.
    pub fn scatter_choice(&self) -> Option<&str> {
        self.scatter.as_deref()
    }
    /// Choose catalog palette `name` (`editing.palettes`) for the brush to
    /// scatter, in place of the chosen terrain. Fill and Replace paint one
    /// terrain, so they need a terrain chosen again.
    pub fn choose_scatter(
        &mut self,
        catalog: &PreviewCatalog,
        name: &str,
    ) -> Result<(), ToolError> {
        let Some(palette) = catalog.editing().palettes.get(name) else {
            return Err(ToolError("The catalog has no palette of this name"));
        };
        self.scatter = Some(name.to_owned());
        self.terrain = None;
        self.erase = None;
        self.road_style = None;
        self.retire_road_of_other_grid(&palette.grid);
        Ok(())
    }
    /// The road style the Road rule draws, when one is chosen.
    pub fn road_style_choice(&self) -> Option<&RoadStyleChoice> {
        self.road_style.as_ref()
    }
    /// Whether a road drawn now is a styled road: the Road rule with a
    /// road style chosen.
    pub fn styled_road_rule(&self) -> bool {
        self.drawing_road() && self.road_style.is_some()
    }
    /// Choose catalog road style `name` (`editing.road_styles`) for the
    /// Road rule to draw, in place of the chosen terrain, Empty row or
    /// palette: finishing a road then prepares one
    /// [`Action::DrawRoad`]. Only with the Road rule. A road being drawn
    /// keeps its points when the style is of its grid, as for a terrain or
    /// palette, and ends otherwise.
    pub fn choose_road_style(
        &mut self,
        catalog: &PreviewCatalog,
        name: &str,
    ) -> Result<(), ToolError> {
        if !self.drawing_road() {
            return Err(ToolError(
                "Road styles draw with Terrain mode's Road rule: press F until the rule row says Road",
            ));
        }
        let Some(style) = catalog.editing().road_styles.get(name) else {
            return Err(ToolError("The catalog has no road style of this name"));
        };
        self.road_style = Some(RoadStyleChoice {
            name: name.to_owned(),
            grid: style.grid.clone(),
        });
        self.terrain = None;
        self.scatter = None;
        self.erase = None;
        self.retire_road_of_other_grid(&style.grid);
        Ok(())
    }
    pub fn placement_choice(&self) -> Option<&str> {
        self.placement.as_deref()
    }
    /// Choose the prototype Place mode puts down; it must be in the palette.
    /// It replaces a chosen stamp.
    pub fn choose_placement(
        &mut self,
        catalog: &PreviewCatalog,
        prototype: &str,
    ) -> Result<(), ToolError> {
        if !object_palette(catalog).contains(&prototype) {
            return Err(ToolError(
                "The catalog does not allow placing this prototype",
            ));
        }
        if self.placement.as_deref() != Some(prototype) {
            self.facing = None;
            self.look = None;
        }
        self.placement = Some(prototype.into());
        self.stamp = None;
        self.copy = None;
        self.erase_objects = false;
        self.object_scatter = None;
        Ok(())
    }
    /// The facing the next placement gets: while the chosen prototype has
    /// a catalog `facing` member and no stamp or copy is chosen. Until R
    /// turns it, the initial one, or its look's ([`Self::facing_from_look`]).
    ///
    /// A facing the member no longer offers (a catalog reloaded under it)
    /// is never used: the prototype's initial facing stands in.
    pub fn facing_choice<'a>(&'a self, catalog: &'a PreviewCatalog) -> Option<&'a str> {
        let proto = self.placement.as_deref()?;
        let member = catalog.facing(proto)?;
        if self.stamp_chosen() || self.erase_objects || self.object_scatter.is_some() {
            return None;
        }
        self.facing
            .as_deref()
            .filter(|value| member.offers(value))
            .or_else(|| initial_facing(catalog, proto))
    }
    /// Whether the next placement leaves its facing to its look (ADR 0025):
    /// nobody has turned it, the chosen look sets the facing field, on some
    /// tiles at least, and the grant has no default for it, which an insert
    /// would write over the look's.
    pub fn facing_from_look(&self, catalog: &PreviewCatalog) -> bool {
        let Some(proto) = self.placement.as_deref() else {
            return false;
        };
        let grant = catalog.editing().objects.get(proto);
        self.facing.is_none()
            && catalog.facing(proto).is_some_and(|member| {
                member.from_look(self.look.as_ref())
                    && !grant.is_some_and(|grant| {
                        grant.defaults.iter().any(|(name, _)| *name == member.field)
                    })
            })
    }
    /// R in Place mode with a prototype with a catalog `facing` member
    /// chosen: the next placement's facing turns one step clockwise, to
    /// the member's next value (`order`, or its values in byte order). With
    /// a look that gives a facing, that is one more step of the round,
    /// before the initial one.
    /// Local view state: it touches no World, so paused editing does not
    /// block it.
    pub fn turn_facing(&mut self, catalog: &PreviewCatalog) -> Result<(), ToolError> {
        if self.mode != ToolMode::Place {
            return Err(ToolError("Facings are only in Place mode"));
        }
        let refused = ToolError("Choose a prototype with facings in the palette first");
        let current = self.facing_choice(catalog).ok_or(refused)?.to_owned();
        let member = self
            .placement
            .as_deref()
            .and_then(|proto| catalog.facing(proto))
            .ok_or(refused)?;
        if self.facing_from_look(catalog) {
            self.facing = Some(current);
            return Ok(());
        }
        self.facing = Some(member.next(Some(&current)));
        // Around once: back to the look's own, where it gives one.
        if self.facing_choice(catalog)
            == self
                .placement
                .as_deref()
                .and_then(|proto| initial_facing(catalog, proto))
        {
            let turned = self.facing.take();
            if !self.facing_from_look(catalog) {
                self.facing = turned;
            }
        }
        Ok(())
    }
    /// The look the next placement gets, `None` for the prototype's mix
    /// `default`; the outer `None` when the chosen prototype has no
    /// variants, or a stamp, a copy, Erase objects or a catalog scatter is
    /// chosen. Scattering the chosen prototype uses its look.
    #[allow(clippy::option_option)]
    pub fn look_choice(&self, world: &World) -> Option<Option<&VariantChoice>> {
        let proto = self.placement.as_deref()?;
        world.variants(proto)?;
        let preset = self
            .object_scatter
            .as_ref()
            .is_some_and(|scatter| scatter.preset.is_some());
        (!self.stamp_chosen() && !self.erase_objects && !preset).then_some(self.look.as_ref())
    }
    /// Choose the look the next placement of the chosen prototype gets: one
    /// of [`looks`]. Local view state, as a facing is.
    pub fn choose_look(
        &mut self,
        world: &World,
        look: Option<VariantChoice>,
    ) -> Result<(), ToolError> {
        if self.mode != ToolMode::Place {
            return Err(ToolError("Looks are chosen in Place mode"));
        }
        let proto = self.placement.as_deref();
        if self.look_choice(world).is_none()
            || !proto.is_some_and(|proto| looks(world, proto).contains(&look))
        {
            return Err(ToolError(
                "Choose a prototype with this look in the palette first",
            ));
        }
        self.look = look;
        Ok(())
    }
    /// V in Place mode: the next of [`looks`], wrapping.
    pub fn next_look(&mut self, world: &World) -> Result<(), ToolError> {
        let refused = ToolError("Choose a prototype with variants in the palette first");
        self.look_choice(world).ok_or(refused)?;
        let all = looks(world, self.placement.as_deref().ok_or(refused)?);
        let at = all.iter().position(|look| *look == self.look);
        let next = at.map_or(0, |at| (at + 1) % all.len());
        self.choose_look(world, all[next].clone())
    }
    /// Whether the inspector shows object `uid`'s list of looks open.
    pub fn look_list_open(&self, uid: &str) -> bool {
        self.look_list.as_deref() == Some(uid)
    }
    /// Open the inspected object's list of looks, or close it.
    pub fn toggle_look_list(&mut self, inspector: &Inspector<'_>) -> Result<(), ToolError> {
        let Some(SelectionSummary::Object { uid, .. }) = &inspector.selection else {
            return Err(ToolError("Select an object to change its look"));
        };
        if inspector.look.is_none() {
            return Err(ToolError("This object's type has no variants"));
        }
        self.look_list = (!self.look_list_open(uid)).then(|| (*uid).to_owned());
        Ok(())
    }
    /// Give the inspected object `look` ([`Action::SetLook`]); the session
    /// checks everything again.
    pub fn look_action(
        &self,
        inspector: &Inspector<'_>,
        look: Option<VariantChoice>,
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        match (&inspector.selection, &inspector.stamp, &inspector.look) {
            (
                Some(SelectionSummary::Object {
                    uid,
                    deletable: true,
                    ..
                }),
                Some(stamp),
                Some(_),
            ) => Ok(Action::SetLook {
                uid: (*uid).into(),
                look,
                expected: stamp.revision,
            }),
            (Some(SelectionSummary::Object { .. }), _, Some(_)) => Err(ToolError(
                "The catalog does not allow changing the look of this object's type",
            )),
            _ => Err(ToolError(
                "Select an object of a type with variants to change its look",
            )),
        }
    }
    /// Whether Place mode's Erase objects row is chosen.
    pub fn erasing_objects(&self) -> bool {
        self.erase_objects
    }
    /// Choose Place mode's Erase objects row: a press-drag then erases the
    /// objects under the brush. The catalog must grant at least one object
    /// prototype. It replaces a chosen stamp or copy, as a prototype row
    /// does; the chosen prototype stays chosen underneath.
    pub fn choose_erase_objects(&mut self, catalog: &PreviewCatalog) -> Result<(), ToolError> {
        if object_palette(catalog).is_empty() {
            return Err(ToolError(
                "The catalog grants no object prototype to erase (editing.objects)",
            ));
        }
        self.erase_objects = true;
        self.object_scatter = None;
        self.stamp = None;
        self.copy = None;
        Ok(())
    }
    /// What the object scatter brush scatters, while it is chosen.
    pub fn object_scatter(&self) -> Option<&ScatterChoice> {
        self.object_scatter.as_ref()
    }
    /// Choose the object scatter brush: with the catalog scatter `preset`,
    /// at its own density and distance, or with the chosen prototype. The
    /// chosen prototype stays chosen underneath a catalog scatter. Choosing
    /// what is chosen already changes nothing.
    pub fn choose_object_scatter(
        &mut self,
        catalog: &PreviewCatalog,
        preset: Option<&str>,
    ) -> Result<(), ToolError> {
        if self
            .object_scatter
            .as_ref()
            .is_some_and(|chosen| chosen.preset.as_deref() == preset)
        {
            return Ok(());
        }
        let (density, distance) = match preset {
            Some(name) => catalog
                .editing()
                .scatters
                .get(name)
                .map(|scatter| (scatter.density, scatter.distance))
                .ok_or(ToolError("The catalog has no scatter of this name"))?,
            None if self.placement.is_none() => {
                return Err(ToolError("Choose a prototype in the palette first"));
            }
            None => SCATTER_START,
        };
        self.stamp = None;
        self.copy = None;
        self.erase_objects = false;
        self.object_scatter = Some(ScatterChoice {
            preset: preset.map(str::to_owned),
            density,
            distance,
        });
        Ok(())
    }
    /// Scatter denser (`more`) or thinner: the next of
    /// [`SCATTER_DENSITIES`]; at the end of them nothing changes.
    pub fn step_scatter_density(&mut self, more: bool) {
        if let Some(scatter) = &mut self.object_scatter {
            let next = if more {
                SCATTER_DENSITIES
                    .into_iter()
                    .find(|density| *density > scatter.density)
            } else {
                SCATTER_DENSITIES
                    .into_iter()
                    .rev()
                    .find(|density| *density < scatter.density)
            };
            scatter.density = next.unwrap_or(scatter.density);
        }
    }
    /// Scatter one tile further apart (`more`) or closer together, within 1
    /// to [`tilewright_editor_preview::MAXIMUM_SCATTER_DISTANCE`].
    pub fn step_scatter_distance(&mut self, more: bool) {
        if let Some(scatter) = &mut self.object_scatter {
            scatter.distance = if more {
                scatter.distance.saturating_add(1)
            } else {
                scatter.distance.saturating_sub(1)
            }
            .clamp(1, tilewright_editor_preview::MAXIMUM_SCATTER_DISTANCE);
        }
    }
    /// The settings a scatter begun now records.
    ///
    /// # Errors
    /// When the scatter is not chosen, or the catalog has it no longer.
    pub fn scatter_settings(&self, catalog: &PreviewCatalog) -> Result<ObjectScatter, ToolError> {
        let chosen = self
            .object_scatter
            .as_ref()
            .ok_or(ToolError("Choose what to scatter in the sidebar first"))?;
        let mut scatter = match &chosen.preset {
            Some(name) => catalog
                .editing()
                .scatters
                .get(name)
                .cloned()
                .ok_or(ToolError("The catalog has no scatter of this name"))?,
            None => ObjectScatter {
                entries: vec![ScatterEntry {
                    proto: self
                        .placement
                        .clone()
                        .ok_or(ToolError("Choose a prototype in the palette first"))?,
                    look: self.look.clone(),
                    weight: 1,
                }],
                ..ObjectScatter::default()
            },
        };
        scatter.density = chosen.density;
        scatter.distance = chosen.distance;
        Ok(scatter)
    }
    /// The catalog scatters the palette filter keeps, in name order, by the
    /// same rule as the prototype rows.
    pub fn filtered_scatters<'a>(&self, catalog: &'a PreviewCatalog) -> Vec<&'a str> {
        let filter = self.palette_filter();
        catalog
            .editing()
            .scatters
            .keys()
            .map(String::as_str)
            .filter(|name| palette_matches(name, filter))
            .collect()
    }
    /// The running object scatter, if any.
    pub fn scatter_brush(&self) -> Option<&ScatterBrush> {
        self.scatter_brush.as_ref()
    }
    /// Begin an object scatter at plane cell `cell`, as
    /// [`Self::begin_area_erase`] begins an erase, with `seed`. The settings
    /// are fixed now ([`Self::scatter_settings`]).
    pub fn begin_scatter_brush(
        &mut self,
        catalog: &PreviewCatalog,
        cell: &SelectionKey,
        seed: u32,
        expected: [u8; 32],
        generation: u64,
        paused: bool,
    ) -> Result<(), ToolError> {
        available(paused)?;
        if self.mode != ToolMode::Place {
            return Err(ToolError("Place tool is not active"));
        }
        let scatter = self.scatter_settings(catalog)?;
        let SelectionKey::Cell {
            plane, layer, x, y, ..
        } = cell
        else {
            return Err(ToolError("Scattering objects requires a tile"));
        };
        let (_, _, bounds) = catalog.view();
        self.retire_draft();
        let mut brush = ScatterBrush::begin(
            plane.clone(),
            *layer,
            (scatter, seed),
            self.brush,
            expected,
            generation,
            bounds,
        );
        brush.stamp([*x, *y]);
        self.stroke = None;
        self.line = None;
        self.area_erase = None;
        self.scatter_brush = Some(brush);
        Ok(())
    }
    /// The prototype filter an area erase begun now would record: `None`
    /// (every granted prototype) while the palette filter is empty, else
    /// the palette's prototypes ([`object_palette`]) whose id the filter
    /// keeps ([`palette_matches`]): exactly the rows it shows, in
    /// increasing byte order.
    ///
    /// # Errors
    /// When the filter keeps no granted prototype, or more than
    /// [`crate::remove_objects::MAXIMUM_FILTER_PROTOS`].
    pub fn area_erase_filter(
        &self,
        catalog: &PreviewCatalog,
    ) -> Result<Option<Vec<String>>, ToolError> {
        let filter = self.palette_filter();
        if filter.is_empty() {
            return Ok(None);
        }
        // The palette's own list ([`object_palette`], capped at
        // [`MAX_CHOICES`]), so the filter keeps exactly the rows it shows.
        let mut kept: Vec<String> = object_palette(catalog)
            .into_iter()
            .filter(|proto| palette_matches(proto, filter))
            .map(str::to_owned)
            .collect();
        kept.sort_unstable();
        kept.dedup();
        if kept.is_empty() {
            return Err(ToolError(
                "No granted prototype matches the filter: clear it to erase every granted object",
            ));
        }
        if kept.len() > crate::remove_objects::MAXIMUM_FILTER_PROTOS {
            return Err(ToolError(
                "More than 64 prototypes match the filter: narrow it, or clear it to erase every granted object",
            ));
        }
        Ok(Some(kept))
    }
    /// The catalog stamp a tile click puts down, when one is chosen.
    pub fn stamp_choice(&self) -> Option<&str> {
        self.stamp.as_deref()
    }
    /// How the chosen stamp is turned and mirrored.
    pub fn stamp_turn(&self) -> crate::stamps::StampTurn {
        self.stamp_turn
    }
    /// Choose catalog stamp `name` (`editing.stamps`) for Place mode to put
    /// down instead of a prototype. Another stamp starts in its catalog
    /// layout; choosing the chosen one again keeps its turn.
    pub fn choose_stamp(&mut self, catalog: &PreviewCatalog, name: &str) -> Result<(), ToolError> {
        if !catalog.editing().stamps.contains_key(name) {
            return Err(ToolError("The catalog has no stamp of this name"));
        }
        if self.stamp.as_deref() != Some(name) {
            self.stamp_turn = crate::stamps::StampTurn::NONE;
        }
        self.stamp = Some(name.into());
        self.copy = None;
        self.erase_objects = false;
        self.object_scatter = None;
        Ok(())
    }
    /// Whether a tile click in Place mode puts a stamp down: a catalog
    /// stamp or a copy captured from the map is chosen.
    pub fn stamp_chosen(&self) -> bool {
        self.stamp.is_some() || self.copy.is_some()
    }
    /// The copy captured from the map a tile click puts down, when it is
    /// chosen.
    pub fn copy_choice(&self) -> Option<&crate::capture::CapturedCopy> {
        self.copy.as_ref()
    }
    /// Drop the captured copy; Place mode goes back to the chosen
    /// prototype. Whether there was one.
    pub fn drop_copy(&mut self) -> bool {
        self.copy.take().is_some()
    }
    /// Copy area, while it is armed or dragged.
    pub fn capture_gesture(&self) -> Option<crate::capture::CaptureGesture> {
        self.capture
    }
    /// C: arm Copy area in Place mode, so the next press on a tile starts
    /// a rectangle, or disarm it. An open portal step ends, so the press is
    /// not also a pick. Whether it is armed now.
    pub fn toggle_capture(&mut self) -> Result<bool, ToolError> {
        if self.mode != ToolMode::Place {
            return Err(ToolError("Copy area is only in Place mode"));
        }
        if self.capture.take().is_some() {
            return Ok(false);
        }
        self.portal = None;
        self.capture = Some(crate::capture::CaptureGesture::Armed);
        Ok(true)
    }
    /// End a rectangle being dragged, copying nothing; Copy area stays
    /// armed. Whether one was dragged.
    pub fn abandon_capture_drag(&mut self) -> bool {
        if !matches!(
            self.capture,
            Some(crate::capture::CaptureGesture::Dragging { .. })
        ) {
            return false;
        }
        self.capture = Some(crate::capture::CaptureGesture::Armed);
        true
    }
    /// End Copy area, armed or dragged, copying nothing. Whether it was on.
    pub fn stop_capture(&mut self) -> bool {
        self.capture.take().is_some()
    }
    /// A press on view tile `at` while Copy area is armed: the rectangle
    /// starts there.
    pub fn begin_capture(&mut self, at: [i64; 2]) -> Result<(), ToolError> {
        if self.mode != ToolMode::Place || self.capture.is_none() {
            return Err(ToolError("Copy area is not armed"));
        }
        self.capture = Some(crate::capture::CaptureGesture::Dragging { start: at, end: at });
        Ok(())
    }
    /// The pointer over view tile `at` while the rectangle is dragged.
    pub fn extend_capture(&mut self, at: [i64; 2]) {
        if let Some(crate::capture::CaptureGesture::Dragging { end, .. }) = &mut self.capture {
            *end = at;
        }
    }
    /// The rectangle being dragged, clipped to the view.
    pub fn capture_area(&self, catalog: &PreviewCatalog) -> Option<crate::capture::Area> {
        match self.capture? {
            crate::capture::CaptureGesture::Dragging { start, end } => {
                crate::capture::Area::between(catalog, start, end)
            }
            crate::capture::CaptureGesture::Armed => None,
        }
    }
    /// Release: copy the dragged rectangle of the committed `world`. The
    /// copy becomes the chosen stamp, in its captured layout, and Copy area
    /// ends; a refusal copies nothing, keeps the earlier choice and leaves
    /// Copy area armed for another try. `None` when no rectangle is
    /// dragged.
    pub fn finish_capture(
        &mut self,
        world: &World,
        catalog: &PreviewCatalog,
    ) -> Option<Result<usize, crate::capture::CaptureRefusal>> {
        self.finish_capture_shown(world, catalog, &std::collections::BTreeSet::new())
    }
    /// [`Self::finish_capture`] leaving out the objects on the `hidden`
    /// render layers ([`crate::capture::Contents::of_shown`]).
    pub fn finish_capture_shown(
        &mut self,
        world: &World,
        catalog: &PreviewCatalog,
        hidden: &std::collections::BTreeSet<String>,
    ) -> Option<Result<usize, crate::capture::CaptureRefusal>> {
        let area = self.capture_area(catalog);
        if !matches!(
            self.capture?,
            crate::capture::CaptureGesture::Dragging { .. }
        ) {
            return None;
        }
        self.capture = Some(crate::capture::CaptureGesture::Armed);
        let copy = match area
            .map(|area| crate::capture::CapturedCopy::capture_shown(world, catalog, area, hidden))
        {
            Some(Ok(copy)) => copy,
            Some(Err(refusal)) => return Some(Err(refusal)),
            None => return Some(Err(crate::capture::CaptureRefusal::Empty)),
        };
        let count = copy.objects().len();
        self.copy = Some(copy);
        self.stamp = None;
        self.erase_objects = false;
        self.object_scatter = None;
        self.stamp_turn = crate::stamps::StampTurn::NONE;
        self.capture = None;
        Some(Ok(count))
    }
    /// R: turn the chosen stamp a quarter turn clockwise. Local view state:
    /// it touches no World, so paused editing does not block it.
    pub fn turn_stamp(&mut self) -> Result<(), ToolError> {
        self.stamp_ready()?;
        self.stamp_turn = self.stamp_turn.turned();
        Ok(())
    }
    /// M: flip the chosen stamp left to right on screen in `view`, the
    /// active view's projection, as shown
    /// ([`crate::stamps::StampTurn::flipped_on_screen`]).
    pub fn mirror_stamp(&mut self, view: crate::stamps::StampView) -> Result<(), ToolError> {
        self.stamp_ready()?;
        self.stamp_turn = self.stamp_turn.flipped_on_screen(view);
        Ok(())
    }
    fn stamp_ready(&self) -> Result<(), ToolError> {
        if self.mode != ToolMode::Place {
            return Err(ToolError("Stamps are only in Place mode"));
        }
        if !self.stamp_chosen() {
            return Err(ToolError("Choose a stamp in the sidebar first"));
        }
        Ok(())
    }
    /// The chosen stamp's objects as a click would record them: turned and
    /// mirrored, in catalog order (a copy's in capture order). `None`
    /// without a copy or a chosen stamp the catalog has.
    pub fn stamp_objects(
        &self,
        catalog: &PreviewCatalog,
    ) -> Option<Vec<crate::stamp::StampObject>> {
        if let Some(copy) = &self.copy {
            return Some(crate::stamps::turned_objects(
                copy.objects(),
                self.stamp_turn,
            ));
        }
        let stamp = catalog.editing().stamps.get(self.stamp.as_deref()?)?;
        Some(crate::stamps::stamp_objects(stamp, self.stamp_turn))
    }
    /// The catalog stamps the palette filter keeps, in name order, by the
    /// same rule as the prototype rows.
    pub fn filtered_stamps<'a>(&self, catalog: &'a PreviewCatalog) -> Vec<&'a str> {
        let filter = self.palette_filter();
        crate::stamps::catalog_stamps(catalog)
            .map(|(name, _)| name)
            .filter(|name| palette_matches(name, filter))
            .collect()
    }
    /// The palette filter's committed text (an active composition is not
    /// part of it until committed).
    pub fn palette_filter(&self) -> &str {
        match &self.draft {
            Some(Draft {
                kind: DraftKind::Filter,
                input,
                ..
            }) => input.text(),
            _ => &self.filter,
        }
    }
    pub fn filter_focused(&self) -> bool {
        matches!(
            self.draft,
            Some(Draft {
                kind: DraftKind::Filter,
                ..
            })
        )
    }
    /// The palette rows the filter keeps, in palette order. It narrows the
    /// view only: choosing and placing still check the whole palette.
    pub fn filtered_palette<'a>(&self, catalog: &'a PreviewCatalog) -> Vec<&'a str> {
        let filter = self.palette_filter();
        object_palette(catalog)
            .into_iter()
            .filter(|proto| palette_matches(proto, filter))
            .collect()
    }
    /// Give keyboard focus to the palette filter, keeping its text, with the
    /// caret at the end. Only in Place mode; paused editing does not block
    /// it because the filter never touches the World. Any other draft is
    /// discarded and an open portal step ends, as when another field is
    /// begun.
    pub fn focus_filter(&mut self) -> Result<(), ToolError> {
        if self.mode != ToolMode::Place {
            return Err(ToolError("The palette filter is only in Place mode"));
        }
        if self.filter_focused() {
            return Ok(());
        }
        let text = std::mem::take(&mut self.filter);
        let identity = self
            .next_draft
            .checked_add(1)
            .ok_or(ToolError("Draft identity exhausted"))?;
        // The shared field edits the filter, like every other text draft.
        let input = FieldInput::with_limit(text.clone(), identity, MAX_FILTER_BYTES);
        let input = match input {
            Ok(input) => input,
            Err(error) => {
                self.filter = text;
                return Err(error);
            }
        };
        self.next_draft = identity;
        // A new draft ends an open portal step: a tile click while the
        // filter is focused places, it does not pick.
        self.portal = None;
        self.draft = Some(Draft {
            stamp: None,
            kind: DraftKind::Filter,
            opened: input.text().to_owned(),
            input,
        });
        Ok(())
    }
    /// Release filter focus and keep its committed text (Enter, or a click
    /// anywhere else). An uncommitted composition is dropped.
    pub fn release_filter(&mut self) {
        if self.filter_focused() {
            self.retire_draft();
        }
    }
    /// Esc for the filter: clear its text and release its focus. Returns
    /// whether there was anything to clear; `false` means Esc keeps its
    /// next meaning.
    pub fn clear_filter(&mut self) -> bool {
        let focused = self.filter_focused();
        if focused {
            self.draft = None;
        }
        let had_text = !self.filter.is_empty();
        self.filter.clear();
        focused || had_text
    }
    /// One placement on the exact cell `cell` picked from the current
    /// frame: the chosen stamp anchored there ([`Action::PlaceObjects`],
    /// turned and mirrored), or else one object of the chosen prototype.
    /// The session checks the grants, view and revision again.
    pub fn place_action(
        &self,
        catalog: &PreviewCatalog,
        cell: &SelectionKey,
        expected: [u8; 32],
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        if self.mode != ToolMode::Place {
            return Err(ToolError("Place tool is not active"));
        }
        if self.erase_objects {
            return Err(ToolError(
                "Erase objects drags the brush over the map; it does not place",
            ));
        }
        if self.object_scatter.is_some() {
            return Err(ToolError(
                "Scatter drags the brush over the map; it does not place one object",
            ));
        }
        if self.stamp_chosen() {
            let objects = self
                .stamp_objects(catalog)
                .ok_or(ToolError("Choose a stamp in the sidebar"))?;
            let SelectionKey::Cell {
                plane, layer, x, y, ..
            } = cell
            else {
                return Err(ToolError("Place requires a tile"));
            };
            return Ok(Action::PlaceObjects {
                plane: plane.clone(),
                layer: *layer,
                x: *x,
                y: *y,
                objects,
                expected,
            });
        }
        let proto = self
            .placement
            .as_ref()
            .filter(|proto| object_palette(catalog).contains(&proto.as_str()))
            .ok_or(ToolError("Choose a prototype to place in the palette"))?;
        let SelectionKey::Cell {
            plane, layer, x, y, ..
        } = cell
        else {
            return Err(ToolError("Place requires a tile"));
        };
        let facing = self
            .facing_choice(catalog)
            .filter(|_| !self.facing_from_look(catalog))
            .map(str::to_owned);
        Ok(Action::Place {
            plane: plane.clone(),
            layer: *layer,
            x: *x,
            y: *y,
            proto: proto.clone(),
            facing,
            look: self.look.clone(),
            expected,
        })
    }
    pub fn begin_field(
        &mut self,
        inspector: &Inspector<'_>,
        field: &str,
        paused: bool,
    ) -> Result<(), ToolError> {
        available(paused)?;
        let row = inspector
            .rows
            .iter()
            .find(|row| row.name == field && row.editable)
            .ok_or(ToolError("Field is read-only or absent from inspector"))?;
        let stamp = inspector
            .stamp
            .clone()
            .ok_or(ToolError("No valid selection"))?;
        // A value its look gives is where the object's own starts.
        let shown = row.current.or(row.from_variant);
        let text = shown.map_or_else(String::new, scalar_text);
        if text.len() > MAX_INPUT_BYTES {
            return Err(ToolError("Input exceeds byte budget"));
        }
        // Every field type is edited by the shared field: a boolean, an
        // integer, a number and a reference are typed text drafts like a
        // string, and each keeps its own parsing and wording in `parse_scalar`.
        let input = self.new_draft_input(text, MAX_INPUT_BYTES)?;
        self.retire_draft();
        self.draft = Some(Draft {
            stamp: Some(stamp),
            kind: DraftKind::Field(field.into()),
            opened: input.text().to_owned(),
            input,
        });
        Ok(())
    }
    pub fn begin_move(&mut self, inspector: &Inspector<'_>, paused: bool) -> Result<(), ToolError> {
        available(paused)?;
        let Some(SelectionSummary::Object {
            at: Some([x, y]),
            movable: true,
            ..
        }) = inspector.selection
        else {
            return Err(ToolError("Selection has no movement capability"));
        };
        let stamp = inspector
            .stamp
            .clone()
            .ok_or(ToolError("No valid selection"))?;
        let input = self.new_draft_input(format!("{x},{y}"), MAX_INPUT_BYTES)?;
        self.retire_draft();
        self.draft = Some(Draft {
            stamp: Some(stamp),
            kind: DraftKind::Move,
            opened: input.text().to_owned(),
            input,
        });
        Ok(())
    }
    /// Begin typing the inspected object's sub-layer.
    pub fn begin_sub_layer(
        &mut self,
        inspector: &Inspector<'_>,
        paused: bool,
    ) -> Result<(), ToolError> {
        available(paused)?;
        let (uid, stamp) = orderable(inspector)?;
        let sub_layer = stack_order::place(inspector.world, uid)
            .ok_or(ToolError("The object is no longer in the world"))?
            .sub_layer;
        let input = self.new_draft_input(sub_layer.to_string(), MAX_INPUT_BYTES)?;
        self.retire_draft();
        self.draft = Some(Draft {
            stamp: Some(stamp.clone()),
            kind: DraftKind::SubLayer,
            opened: input.text().to_owned(),
            input,
        });
        Ok(())
    }
    /// Whether a sub-layer draft is open.
    pub fn sub_layer_draft(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| matches!(draft.kind, DraftKind::SubLayer))
    }
    /// Move the inspected object within its render layer and sub-layer on
    /// its tile. At the end it is refused with what holds it there; the
    /// session checks everything again.
    pub fn reorder_action(
        &self,
        inspector: &Inspector<'_>,
        to: StackMove,
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        let (uid, stamp) = orderable(inspector)?;
        Ok(Action::Reorder {
            uid: uid.into(),
            to,
            expected: stamp.revision,
        })
    }
    /// Replace selection with exact UTF-8 atomically; commit any active preedit.
    pub fn input(&mut self, text: &str) -> Result<(), ToolError> {
        self.input_mut()?.input(text)
    }
    pub fn backspace(&mut self) {
        if let Some(draft) = &mut self.draft {
            // Legacy callers need no error result. Composition blocks deletion;
            // native dispatch handles IME keys before calling this method.
            let _ = draft.input.backspace();
        }
    }
    /// Discard local input: the text draft, an open portal step and any
    /// running brush stroke or Ramp or Cliff gesture. The palette filter
    /// only loses focus; its
    /// committed text stays.
    pub fn cancel(&mut self) {
        self.retire_draft();
        self.portal = None;
        self.stroke = None;
        self.line = None;
        self.area_erase = None;
        self.scatter_brush = None;
    }
    /// End the current draft. A focused filter keeps its committed text.
    /// A new draft or step also ends an open portal step.
    fn retire_draft(&mut self) {
        self.portal = None;
        if let Some(Draft {
            kind: DraftKind::Filter,
            input,
            ..
        }) = self.draft.take()
        {
            input.text().clone_into(&mut self.filter);
        }
    }
    /// A copy of the open draft, to put back with [`Self::reopen_draft`]
    /// if its action is refused; `None` without one.
    pub fn keep_draft(&self) -> Option<KeptDraft> {
        self.draft.clone().map(KeptDraft)
    }
    /// Put back `kept`, after a dispatch of its action was refused and the
    /// frame rebuilt: a refused draft stays open with its text. A field or
    /// move draft is stamped again for `inspector`'s frame, and is not put
    /// back when the selection or the source revision changed. Nothing
    /// happens when a draft is open already.
    pub fn reopen_draft(&mut self, kept: KeptDraft, inspector: &Inspector<'_>) {
        if self.draft.is_some() {
            return;
        }
        let KeptDraft(mut draft) = kept;
        if let Some(stamp) = &mut draft.stamp {
            match &inspector.stamp {
                Some(now) if now.key == stamp.key && now.revision == stamp.revision => {
                    *stamp = now.clone();
                }
                _ => return,
            }
        }
        self.draft = Some(draft);
    }
    /// Whether the open draft's text differs from the text it opened with:
    /// leaving a draft that was not edited applies nothing.
    pub fn draft_edited(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| draft.input.text() != draft.opened)
    }
    pub fn draft_text(&self) -> Option<&str> {
        self.draft.as_ref().map(|draft| draft.input.text())
    }
    pub fn draft_snapshot(&self) -> Option<TextInputSnapshot> {
        self.draft.as_ref().map(|draft| draft.input.snapshot())
    }
    pub fn input_revision(&self) -> Option<TextRevision> {
        self.draft.as_ref().map(|draft| draft.input.revision())
    }
    pub fn is_composing(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| draft.input.is_composing())
    }
    pub fn set_selection(
        &mut self,
        selection: TextSelection,
        presented: TextRevision,
    ) -> Result<(), ToolError> {
        self.input_mut()?.set_selection(selection, presented)
    }
    pub fn select_all(&mut self) -> Result<(), ToolError> {
        self.input_mut()?.select_all()
    }
    pub fn delete(&mut self) -> Result<(), ToolError> {
        self.input_mut()?.delete()
    }
    pub fn update_preedit(&mut self, text: &str, start: i32, length: i32) -> Result<(), ToolError> {
        self.input_mut()?.update_preedit(text, start, length)
    }
    pub fn cancel_preedit(&mut self) -> Result<(), ToolError> {
        self.input_mut()?.cancel_preedit()
    }

    /// The shared field's state while it edits the open draft.
    pub fn shared_draft(&self) -> Option<&SharedInput> {
        self.draft.as_ref().map(|draft| draft.input.shared())
    }

    fn input_mut(&mut self) -> Result<&mut FieldInput, ToolError> {
        self.draft
            .as_mut()
            .map(|draft| &mut draft.input)
            .ok_or(ToolError("No input draft"))
    }

    /// A draft of at most `limit` bytes, edited by the shared field.
    fn new_draft_input(&mut self, text: String, limit: usize) -> Result<FieldInput, ToolError> {
        let identity = self
            .next_draft
            .checked_add(1)
            .ok_or(ToolError("Draft identity exhausted"))?;
        let input = FieldInput::with_limit(text, identity, limit)?;
        self.next_draft = identity;
        Ok(input)
    }
    pub fn build_action(
        &self,
        inspector: &Inspector<'_>,
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        let draft = self.draft.as_ref().ok_or(ToolError("No input draft"))?;
        let Some(stamp) = draft.stamp.as_ref() else {
            return Err(ToolError(if self.zone_draft().is_some() {
                "Zone drafts are applied as zone actions"
            } else if self.anchor_draft().is_some() {
                "Anchor drafts are applied as anchor actions"
            } else if self.portal_draft().is_some() {
                "Portal drafts are applied as portal actions"
            } else {
                "The palette filter is never applied"
            }));
        };
        if inspector.stamp.as_ref() != Some(stamp) {
            return Err(ToolError(
                "Draft selection, generation or source revision is stale",
            ));
        }
        if draft.input.is_composing() {
            return Err(ToolError("Finish or cancel composition before applying"));
        }
        let SelectionKey::Object { uid } = &stamp.key else {
            return Err(ToolError("Draft requires an object"));
        };
        match &draft.kind {
            DraftKind::Field(field) => {
                let row = inspector
                    .rows
                    .iter()
                    .find(|row| row.name == field && row.editable)
                    .ok_or(ToolError("Field is no longer editable"))?;
                let value = parse_scalar(&row.spec.field_type, draft.input.text(), inspector)?;
                Ok(Action::SetField {
                    uid: uid.clone(),
                    field: field.clone(),
                    value,
                    expected: stamp.revision,
                })
            }
            DraftKind::Filter => Err(ToolError("The palette filter is never applied")),
            DraftKind::ZoneName { .. } | DraftKind::ZoneCreate { .. } => {
                Err(ToolError("Zone drafts are applied as zone actions"))
            }
            DraftKind::AnchorCreate { .. } => {
                Err(ToolError("Anchor drafts are applied as anchor actions"))
            }
            DraftKind::PortalLocation { .. } => {
                Err(ToolError("Portal drafts are applied as portal actions"))
            }
            DraftKind::SubLayer => {
                orderable(inspector)?;
                let sub_layer = draft.input.text().trim().parse().map_err(|_| {
                    ToolError("The sub-layer must be a whole number from -32768 to 32767")
                })?;
                Ok(Action::SetSubLayer {
                    uid: uid.clone(),
                    sub_layer,
                    expected: stamp.revision,
                })
            }
            DraftKind::Move => {
                if !matches!(
                    inspector.selection,
                    Some(SelectionSummary::Object { movable: true, .. })
                ) {
                    return Err(ToolError("Selection has no movement capability"));
                }
                let (x, y) = draft
                    .input
                    .text()
                    .split_once(',')
                    .ok_or(ToolError("Enter coordinates as x,y"))?;
                let x = x
                    .trim()
                    .parse()
                    .map_err(|_| ToolError("Invalid x coordinate"))?;
                let y = y
                    .trim()
                    .parse()
                    .map_err(|_| ToolError("Invalid y coordinate"))?;
                Ok(Action::Move {
                    uid: uid.clone(),
                    x,
                    y,
                    expected: stamp.revision,
                })
            }
        }
    }
    /// Delete the inspected object. The selection must be current and its
    /// prototype granted deletion; the session checks both again.
    pub fn remove_action(
        &self,
        inspector: &Inspector<'_>,
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        let stamp = inspector
            .stamp
            .as_ref()
            .ok_or(ToolError("Select an object to delete"))?;
        match inspector.selection {
            Some(SelectionSummary::Object {
                uid,
                deletable: true,
                ..
            }) => Ok(Action::Remove {
                uid: uid.into(),
                expected: stamp.revision,
            }),
            Some(SelectionSummary::Object { .. }) => Err(ToolError(
                "The catalog does not allow deleting this object's type",
            )),
            _ => Err(ToolError("Select an object to delete")),
        }
    }
    pub fn paint_action(
        &self,
        inspector: &Inspector<'_>,
        cell: &SelectionKey,
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        if self.mode != ToolMode::Terrain {
            return Err(ToolError("Terrain tool is not active"));
        }
        let stamp = inspector
            .stamp
            .as_ref()
            .filter(|s| &s.key == cell)
            .ok_or(ToolError("Paint requires the current inspected cell"))?;
        if self.terrain.is_none() && self.erase.is_none() {
            return Err(ToolError("Choose an explicit terrain palette value"));
        }
        let SelectionKey::Cell {
            plane,
            layer,
            grid,
            x,
            y,
        } = cell
        else {
            return Err(ToolError("Paint requires a cell"));
        };
        let proto = self.terrain_value(inspector.catalog, grid)?;
        Ok(Action::Paint {
            plane: plane.clone(),
            layer: *layer,
            grid: grid.clone(),
            x: *x,
            y: *y,
            proto,
            expected: stamp.revision,
        })
    }
}

impl ToolState {
    /// The fill or replace (by the rule) of the chosen terrain from plane
    /// cell `cell`, made for committed revision `expected`: what a click
    /// there prepares, and what the hover preview shows. Needs Terrain mode
    /// with the Fill or Replace rule, a chosen terrain (or Empty row) of
    /// `cell`'s grid that the palette still offers, and editing not paused.
    /// It matches by terrain when the Match by terrain toggle applies to
    /// the grid in `world` ([`Self::by_terrain_in`]).
    pub fn fill_action(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
        cell: &SelectionKey,
        expected: [u8; 32],
        paused: bool,
    ) -> Result<Action, ToolError> {
        available(paused)?;
        if !self.filling() {
            return Err(ToolError(
                "Fill and replace need Terrain mode's Fill or Replace rule",
            ));
        }
        if self.terrain.is_none() && self.erase.is_none() {
            return Err(ToolError("Choose an explicit terrain palette value"));
        }
        let SelectionKey::Cell {
            plane,
            layer,
            grid,
            x,
            y,
        } = cell
        else {
            return Err(ToolError("Fill requires a cell"));
        };
        let proto = self.terrain_value(catalog, grid)?;
        Ok(Action::FillTerrain {
            plane: plane.clone(),
            layer: *layer,
            grid: grid.clone(),
            x: *x,
            y: *y,
            proto,
            contiguous: self.terrain_rule == TerrainRule::Fill,
            by_terrain: self.by_terrain_in(world, grid),
            expected,
        })
    }
    pub fn stroke(&self) -> Option<&Stroke> {
        self.stroke.as_ref()
    }
    /// Begin a drag stroke at the inspected `cell` with the brush and the
    /// chosen terrain (Terrain mode) or zone (Zone mode). Terrain uses the
    /// same capability, palette and freshness checks as a single-cell paint;
    /// both stamp the press cell immediately.
    pub fn begin_stroke(
        &mut self,
        inspector: &Inspector<'_>,
        cell: &SelectionKey,
        paused: bool,
    ) -> Result<(), ToolError> {
        self.begin_seeded_stroke(inspector, cell, paused, 0)
    }
    /// [`ToolState::begin_stroke`], with `seed` for a scatter stroke: one of
    /// the chosen palette ([`ToolState::choose_scatter`]), recorded in its
    /// [`Action::ScatterTerrain`]. Other strokes ignore the seed.
    pub fn begin_seeded_stroke(
        &mut self,
        inspector: &Inspector<'_>,
        cell: &SelectionKey,
        paused: bool,
        seed: u32,
    ) -> Result<(), ToolError> {
        if self.mode == ToolMode::Zone {
            return self.begin_zone_stroke(inspector, cell, paused);
        }
        if self.mode == ToolMode::Sculpt {
            return self.begin_sculpt_stroke(inspector, cell, paused, None);
        }
        if self.filling() {
            return Err(ToolError(
                "The Fill and Replace rules click; they do not drag",
            ));
        }
        if self.drawing_road() {
            return Err(ToolError("The Road rule clicks points; it does not drag"));
        }
        if self.scatter.is_some() {
            return self.begin_scatter_stroke(inspector, cell, paused, seed);
        }
        let Action::Paint {
            plane,
            layer,
            grid,
            x,
            y,
            proto,
            expected,
        } = self.paint_action(inspector, cell, paused)?
        else {
            return Err(ToolError("Paint requires a cell"));
        };
        let generation = inspector
            .stamp
            .as_ref()
            .map(|stamp| stamp.generation)
            .ok_or(ToolError("Paint requires the current inspected cell"))?;
        let (_, _, bounds) = inspector.catalog.view();
        self.retire_draft();
        let mut stroke = Stroke::begin(
            plane,
            layer,
            grid,
            StrokeTarget::Terrain(proto),
            self.brush,
            expected,
            generation,
            bounds,
        );
        stroke.set_by_terrain(self.by_terrain_in(inspector.world, stroke.grid()));
        stroke.stamp([x, y]);
        // A brush stroke and a Ramp or Cliff gesture never run together.
        self.line = None;
        self.stroke = Some(stroke);
        Ok(())
    }
    /// A scatter stroke: checked like a paint, against the chosen palette's
    /// grid instead of a terrain choice.
    fn begin_scatter_stroke(
        &mut self,
        inspector: &Inspector<'_>,
        cell: &SelectionKey,
        paused: bool,
        seed: u32,
    ) -> Result<(), ToolError> {
        available(paused)?;
        if self.mode != ToolMode::Terrain {
            return Err(ToolError("Terrain tool is not active"));
        }
        let stamp = inspector
            .stamp
            .as_ref()
            .filter(|s| &s.key == cell)
            .ok_or(ToolError("Paint requires the current inspected cell"))?;
        let name = self
            .scatter
            .clone()
            .ok_or(ToolError("Choose a palette to scatter"))?;
        let SelectionKey::Cell {
            plane,
            layer,
            grid,
            x,
            y,
        } = cell
        else {
            return Err(ToolError("Paint requires a cell"));
        };
        if inspector
            .catalog
            .editing()
            .palettes
            .get(&name)
            .is_none_or(|palette| &palette.grid != grid)
        {
            return Err(ToolError("The palette is unavailable for this grid"));
        }
        let (_, _, bounds) = inspector.catalog.view();
        self.retire_draft();
        let mut stroke = Stroke::begin(
            plane.clone(),
            *layer,
            grid.clone(),
            StrokeTarget::Scatter {
                palette: name,
                seed,
            },
            self.brush,
            stamp.revision,
            stamp.generation,
            bounds,
        );
        stroke.stamp([*x, *y]);
        // A brush stroke and a Ramp or Cliff gesture never run together.
        self.line = None;
        self.stroke = Some(stroke);
        Ok(())
    }
    /// [`ToolState::begin_stroke`] for the Flatten tool of Sculpt mode,
    /// with the `target` the caller sampled at the press
    /// ([`crate::sculpt::flatten_target`], from the committed World). The
    /// stroke keeps it, whatever heights the drag passes over.
    pub fn begin_flatten_stroke(
        &mut self,
        inspector: &Inspector<'_>,
        cell: &SelectionKey,
        paused: bool,
        target: i32,
    ) -> Result<(), ToolError> {
        if self.mode != ToolMode::Sculpt || self.sculpt != SculptTool::Flatten {
            return Err(ToolError("Flatten strokes are Sculpt mode's Flatten tool"));
        }
        self.begin_sculpt_stroke(inspector, cell, paused, Some(target))
    }
    /// Begin a Ramp or Cliff gesture of Sculpt mode at the inspected
    /// `cell`, with `height` the caller sampled there at the press from
    /// the committed World ([`crate::line_stroke::sample`]): a ramp's start
    /// height, or a cliff's top. A cliff's low side is the chosen one
    /// ([`Self::cliff_drop`]), and its bottom is sampled once the line has
    /// a direction ([`crate::line_stroke::LineStroke::far_height`]); a ramp
    /// checks its slope when Keep walkable applies ([`Self::walkable_in`]).
    /// The brush radius is the corridor's. All are fixed at the press.
    pub fn begin_line_stroke(
        &mut self,
        inspector: &Inspector<'_>,
        cell: &SelectionKey,
        paused: bool,
        height: i32,
    ) -> Result<(), ToolError> {
        available(paused)?;
        if self.mode != ToolMode::Sculpt || !self.sculpt.line() {
            return Err(ToolError(
                "Ramp and Cliff gestures are Sculpt mode's Ramp and Cliff tools",
            ));
        }
        if inspector.catalog.editing().heights.is_none() {
            return Err(ToolError(
                "The catalog does not allow editing heights (editing.heights)",
            ));
        }
        let stamp = inspector
            .stamp
            .as_ref()
            .filter(|s| &s.key == cell)
            .ok_or(ToolError("Sculpting requires the current inspected cell"))?;
        let SelectionKey::Cell {
            plane,
            layer,
            grid,
            x,
            y,
        } = cell
        else {
            return Err(ToolError("Sculpting requires a cell"));
        };
        let shape = if self.sculpt == SculptTool::Ramp {
            LineShape::Ramp {
                from_height: height,
                check_walkable: self.walkable_in(inspector.world),
            }
        } else {
            LineShape::Cliff {
                top: height,
                drop: self.cliff_drop.0,
            }
        };
        self.retire_draft();
        self.stroke = None;
        self.line = Some(LineStroke::begin(
            plane.clone(),
            *layer,
            grid.clone(),
            shape,
            [*x, *y],
            self.brush.radius,
            stamp.revision,
            stamp.generation,
        ));
        Ok(())
    }
    /// The running Ramp or Cliff gesture, if any.
    pub fn line_stroke(&self) -> Option<&LineStroke> {
        self.line.as_ref()
    }
    /// Whether a drag gesture runs: a brush stroke or a Ramp or Cliff
    /// gesture. While one does, it owns the pointer and the keyboard.
    pub fn stroking(&self) -> bool {
        self.stroke.is_some()
            || self.line.is_some()
            || self.area_erase.is_some()
            || self.scatter_brush.is_some()
    }
    /// The frame whose cell mask supplies the running gesture's samples.
    pub fn stroke_generation(&self) -> Option<u64> {
        self.stroke
            .as_ref()
            .map(Stroke::generation)
            .or_else(|| self.line.as_ref().map(LineStroke::generation))
            .or_else(|| self.area_erase.as_ref().map(AreaErase::generation))
            .or_else(|| self.scatter_brush.as_ref().map(ScatterBrush::generation))
    }
    /// End a Ramp or Cliff gesture: its one action, with the ramp's end
    /// height or the cliff's bottom sampled now from `world`, the
    /// committed World; `None` when no such gesture was running. The
    /// gesture ends either way.
    ///
    /// # Errors
    /// A changed frame, a pause, a release on the pressed tile, or the
    /// sample's refusal, in words.
    pub fn finish_line_stroke(
        &mut self,
        world: &World,
        catalog: &PreviewCatalog,
        generation: u64,
        paused: bool,
    ) -> Result<Option<Action>, String> {
        let Some(line) = self.line.take() else {
            return Ok(None);
        };
        if line.generation() != generation {
            return Err("View changed during the brush stroke; nothing was prepared".into());
        }
        available(paused).map_err(|error| error.to_string())?;
        if line.is_point() {
            return Err(line.point_refusal().into());
        }
        line.action(world, catalog).map(Some)
    }
    /// A sculpt stroke samples the ground cell mask like a terrain stroke;
    /// its release raises or lowers the covered cells' heights by
    /// [`Self::sculpt_amount`], fixed at the press, flattens them to
    /// `target`, sampled at the press (required for the Flatten tool), or
    /// smooths them with kernel [`crate::sculpt::SMOOTH_KERNEL`].
    fn begin_sculpt_stroke(
        &mut self,
        inspector: &Inspector<'_>,
        cell: &SelectionKey,
        paused: bool,
        target: Option<i32>,
    ) -> Result<(), ToolError> {
        available(paused)?;
        let goal = match (self.sculpt, target) {
            (SculptTool::Flatten, Some(target)) => StrokeTarget::Flatten { target },
            (SculptTool::Flatten, None) => {
                return Err(ToolError("Flatten samples its target at the press"));
            }
            (SculptTool::Ramp | SculptTool::Cliff, _) => {
                return Err(ToolError(
                    "Ramp and Cliff sample their heights at the press",
                ));
            }
            (SculptTool::Smooth, _) => StrokeTarget::Smooth {
                kernel: crate::sculpt::SMOOTH_KERNEL,
            },
            _ => StrokeTarget::Heights {
                amount: self.sculpt_amount(),
            },
        };
        if inspector.catalog.editing().heights.is_none() {
            return Err(ToolError(
                "The catalog does not allow editing heights (editing.heights)",
            ));
        }
        let stamp = inspector
            .stamp
            .as_ref()
            .filter(|s| &s.key == cell)
            .ok_or(ToolError("Sculpting requires the current inspected cell"))?;
        let SelectionKey::Cell {
            plane,
            layer,
            grid,
            x,
            y,
        } = cell
        else {
            return Err(ToolError("Sculpting requires a cell"));
        };
        let (_, _, bounds) = inspector.catalog.view();
        self.retire_draft();
        let mut stroke = Stroke::begin(
            plane.clone(),
            *layer,
            grid.clone(),
            goal,
            self.brush,
            stamp.revision,
            stamp.generation,
            bounds,
        );
        stroke.set_walkable(self.walkable_in(inspector.world));
        stroke.stamp([*x, *y]);
        // A brush stroke and a Ramp or Cliff gesture never run together.
        self.line = None;
        self.stroke = Some(stroke);
        Ok(())
    }
    /// A zone stroke samples the ground cell mask like a terrain stroke; its
    /// release writes the `zone` grid instead.
    fn begin_zone_stroke(
        &mut self,
        inspector: &Inspector<'_>,
        cell: &SelectionKey,
        paused: bool,
    ) -> Result<(), ToolError> {
        available(paused)?;
        if !inspector.catalog.editing().zones.paint {
            return Err(ToolError(
                "The catalog does not allow painting zones (editing.zones.paint)",
            ));
        }
        let stamp = inspector
            .stamp
            .as_ref()
            .filter(|s| &s.key == cell)
            .ok_or(ToolError("Paint requires the current inspected cell"))?;
        let choice = self
            .zone
            .as_ref()
            .ok_or(ToolError("Choose a zone in the zone palette"))?;
        if let ZoneChoice::Zone(zone) = choice
            && !zone_palette(inspector.world, inspector.catalog).contains(&zone.as_str())
        {
            return Err(ToolError("The chosen zone is no longer defined"));
        }
        let SelectionKey::Cell {
            plane,
            layer,
            grid,
            x,
            y,
        } = cell
        else {
            return Err(ToolError("Paint requires a cell"));
        };
        let (_, _, bounds) = inspector.catalog.view();
        let mut stroke = Stroke::begin(
            plane.clone(),
            *layer,
            grid.clone(),
            StrokeTarget::Zone(choice.value().map(str::to_owned)),
            self.brush,
            stamp.revision,
            stamp.generation,
            bounds,
        );
        self.retire_draft();
        stroke.stamp([*x, *y]);
        // A brush stroke and a Ramp or Cliff gesture never run together.
        self.line = None;
        self.stroke = Some(stroke);
        Ok(())
    }
    /// Add one pointer sample. `cell` must come from the exact cell mask of
    /// the stroke's own frame `generation`; a changed frame ends the stroke.
    pub fn extend_stroke(
        &mut self,
        cell: &SelectionKey,
        generation: u64,
    ) -> Result<usize, ToolError> {
        if let Some(line) = self.line.as_mut() {
            if line.generation() != generation {
                self.line = None;
                return Err(ToolError(
                    "View changed during the brush stroke; nothing was prepared",
                ));
            }
            let SelectionKey::Cell {
                plane,
                layer,
                grid,
                x,
                y,
            } = cell
            else {
                return Err(ToolError("Brush sample is not a terrain cell"));
            };
            if plane != line.plane() || *layer != line.layer() || grid != line.grid() {
                return Err(ToolError("Brush sample is outside the stroke's grid"));
            }
            line.reach([*x, *y]);
            return Ok(0);
        }
        if let Some(erase) = self.area_erase.as_mut() {
            if erase.generation() != generation {
                self.area_erase = None;
                return Err(ToolError(
                    "View changed during the brush stroke; nothing was prepared",
                ));
            }
            // Tiles are the same in every ground grid's mask, so a sample
            // of any grid of the plane and layer counts.
            let SelectionKey::Cell {
                plane, layer, x, y, ..
            } = cell
            else {
                return Err(ToolError("Brush sample is not a terrain cell"));
            };
            if plane != erase.plane() || *layer != erase.layer() {
                return Err(ToolError("Brush sample is outside the stroke's layer"));
            }
            return Ok(erase.stamp([*x, *y]));
        }
        if let Some(brush) = self.scatter_brush.as_mut() {
            if brush.generation() != generation {
                self.scatter_brush = None;
                return Err(ToolError(
                    "View changed during the brush stroke; nothing was prepared",
                ));
            }
            // As for an area erase: a sample of any grid counts.
            let SelectionKey::Cell {
                plane, layer, x, y, ..
            } = cell
            else {
                return Err(ToolError("Brush sample is not a terrain cell"));
            };
            if plane != brush.plane() || *layer != brush.layer() {
                return Err(ToolError("Brush sample is outside the stroke's layer"));
            }
            return Ok(brush.stamp([*x, *y]));
        }
        let stroke = self.stroke.as_mut().ok_or(ToolError("No brush stroke"))?;
        if stroke.generation() != generation {
            self.stroke = None;
            return Err(ToolError(
                "View changed during the brush stroke; nothing was prepared",
            ));
        }
        let SelectionKey::Cell {
            plane,
            layer,
            grid,
            x,
            y,
        } = cell
        else {
            return Err(ToolError("Brush sample is not a terrain cell"));
        };
        if plane != stroke.plane() || *layer != stroke.layer() || grid != stroke.grid() {
            return Err(ToolError("Brush sample is outside the stroke's grid"));
        }
        Ok(stroke.stamp([*x, *y]))
    }
    /// End the gesture. Returns the single paint action for every
    /// covered cell, or `None` when no stroke was running.
    pub fn finish_stroke(
        &mut self,
        generation: u64,
        paused: bool,
    ) -> Result<Option<Action>, ToolError> {
        if let Some(erase) = self.area_erase.take() {
            if erase.generation() != generation {
                return Err(ToolError(
                    "View changed during the brush stroke; nothing was prepared",
                ));
            }
            available(paused)?;
            return erase.into_action().map(Some);
        }
        if let Some(brush) = self.scatter_brush.take() {
            if brush.generation() != generation {
                return Err(ToolError(
                    "View changed during the brush stroke; nothing was prepared",
                ));
            }
            available(paused)?;
            return brush.into_action().map(Some);
        }
        let Some(stroke) = self.stroke.take() else {
            return Ok(None);
        };
        if stroke.generation() != generation {
            return Err(ToolError(
                "View changed during the brush stroke; nothing was prepared",
            ));
        }
        available(paused)?;
        stroke.into_action().map(Some)
    }
    /// Abandon a running stroke or Ramp or Cliff gesture without preparing
    /// anything.
    pub fn cancel_stroke(&mut self) -> bool {
        let line = self.line.take().is_some();
        let erase = self.area_erase.take().is_some();
        let scatter = self.scatter_brush.take().is_some();
        self.stroke.take().is_some() || line || erase || scatter
    }
    /// The running area erase of Place mode, if any.
    pub fn area_erase(&self) -> Option<&AreaErase> {
        self.area_erase.as_ref()
    }
    /// The running area erase, to change in tests ([`AreaErase::cap`]).
    #[doc(hidden)]
    pub fn area_erase_mut(&mut self) -> Option<&mut AreaErase> {
        self.area_erase.as_mut()
    }
    /// Begin an area erase at plane cell `cell`, picked from the exact cell
    /// mask of frame `generation` and made for committed revision
    /// `expected`: Place mode with the Erase objects row chosen, and
    /// editing not paused. The prototype filter is fixed now
    /// ([`Self::area_erase_filter`]); the press cell is stamped at once.
    /// The session checks the grants, view, cap and revision again at the
    /// release, and the preview asks it the same.
    pub fn begin_area_erase(
        &mut self,
        catalog: &PreviewCatalog,
        cell: &SelectionKey,
        expected: [u8; 32],
        generation: u64,
        paused: bool,
    ) -> Result<(), ToolError> {
        available(paused)?;
        if self.mode != ToolMode::Place {
            return Err(ToolError("Place tool is not active"));
        }
        if !self.erase_objects {
            return Err(ToolError("Choose Erase objects in the sidebar first"));
        }
        let SelectionKey::Cell {
            plane, layer, x, y, ..
        } = cell
        else {
            return Err(ToolError("Erasing objects requires a tile"));
        };
        let protos = self.area_erase_filter(catalog)?;
        let (_, _, bounds) = catalog.view();
        self.retire_draft();
        let mut erase = AreaErase::begin(
            plane.clone(),
            *layer,
            protos,
            self.brush,
            expected,
            generation,
            bounds,
        );
        erase.stamp([*x, *y]);
        self.stroke = None;
        self.line = None;
        self.area_erase = Some(erase);
        Ok(())
    }
}

impl ToolState {
    /// The road being drawn with the Road rule, if any.
    pub fn road(&self) -> Option<&Road> {
        self.road.as_ref()
    }
    /// Add plane tile `cell` of the active view as the road's next point,
    /// beginning a road with it when none is drawn. Needs Terrain mode with
    /// the Road rule, editing not paused, and a chosen terrain, palette or
    /// road style of the tile's grid, refused as a brush press is without
    /// one. The tile's committed height in `world` is sampled now, as a
    /// ramp samples its ends; with a road
    /// style that has heights a point whose height would be refused
    /// ([`Road::height`]) is not added, and the refusal says why. A road
    /// begun on the last point of `end`, the styled road this desktop last
    /// published, continues it. Returns whether a point was added: a click
    /// on the last point adds none.
    ///
    /// # Errors
    /// The refusal's words.
    pub fn add_road_point(
        &mut self,
        world: &World,
        catalog: &PreviewCatalog,
        cell: &SelectionKey,
        paused: bool,
        end: Option<&StyledEnd>,
    ) -> Result<bool, String> {
        available(paused)?;
        if !self.drawing_road() {
            return Err("Road points need Terrain mode's Road rule".into());
        }
        let SelectionKey::Cell {
            plane,
            layer,
            grid,
            x,
            y,
        } = cell
        else {
            return Err("Road points are tiles of the view".into());
        };
        if !catalog.tile_in_active_view(plane, *layer, *x, *y) {
            return Err("Road points are tiles of the view".into());
        }
        self.check_road_grid(catalog, grid)?;
        let at = [*x, *y];
        let sample = world
            .planes()
            .get(plane.as_str())
            .and_then(|found| crate::heights::cell_height(found, *layer, at[0], at[1]));
        let Some(road) = &mut self.road else {
            let road = Road::begin(plane.clone(), *layer, grid.clone(), at, sample, end);
            Self::check_point_height(&road, catalog, self.road_style.as_ref())?;
            self.road = Some(road);
            return Ok(true);
        };
        if road.plane() != plane || road.layer() != *layer || road.grid() != grid {
            return Err("Road points must be tiles of the road's own grid".into());
        }
        if road.points().last() == Some(&at) {
            return Ok(false);
        }
        if road.points().len() >= MAXIMUM_ROAD_POINTS {
            return Err("A road has at most 256 points".into());
        }
        let mut longer = road.clone();
        longer.push(at, sample);
        Self::check_point_height(&longer, catalog, self.road_style.as_ref())?;
        *road = longer;
        Ok(true)
    }
    /// With a road style that has heights: refuse `road`'s last point when
    /// its height would be refused ([`Road::height`]).
    fn check_point_height(
        road: &Road,
        catalog: &PreviewCatalog,
        style: Option<&RoadStyleChoice>,
    ) -> Result<(), String> {
        let Some(style) = style else {
            return Ok(());
        };
        let found = catalog
            .editing()
            .road_styles
            .get(&style.name)
            .ok_or("The catalog has no road style of this name")?;
        road.height(
            road.points().len() - 1,
            &style.name,
            found,
            catalog.editing().heights,
        )?;
        Ok(())
    }
    /// The checks a brush press makes of the chosen terrain, Empty row or
    /// palette, for grid `grid`, and of a chosen road style.
    fn check_road_grid(&self, catalog: &PreviewCatalog, grid: &str) -> Result<(), ToolError> {
        if let Some(style) = &self.road_style {
            return match catalog.editing().road_styles.get(&style.name) {
                Some(found) if found.grid == grid => Ok(()),
                _ => Err(ToolError("The road style is unavailable for this grid")),
            };
        }
        if let Some(name) = &self.scatter {
            return match catalog.editing().palettes.get(name) {
                Some(palette) if palette.grid == grid => Ok(()),
                _ => Err(ToolError("The palette is unavailable for this grid")),
            };
        }
        self.terrain_value(catalog, grid)?;
        Ok(())
    }
    /// Whether the road draws from a palette but has no seed yet: a
    /// scatter road, or a road style whose centre or bank is a palette.
    /// The caller draws one from the session's random source and gives it
    /// to [`Self::seed_road`].
    pub fn road_needs_seed(&self, catalog: &PreviewCatalog) -> bool {
        let palette = self.scatter.is_some()
            || self.road_style.as_ref().is_some_and(|style| {
                catalog
                    .editing()
                    .road_styles
                    .get(&style.name)
                    .is_some_and(crate::road::draws_palette)
            });
        palette && self.road.as_ref().is_some_and(|road| road.seed().is_none())
    }
    /// Give the road its scatter seed; a road keeps the first one it gets.
    pub fn seed_road(&mut self, seed: u32) {
        if let Some(road) = &mut self.road {
            road.set_seed(seed);
        }
    }
    /// The road's corridor as a stroke with the current brush and the
    /// chosen terrain, Empty row or palette, made for committed revision
    /// `expected` and frame `generation`: what the preview shows and what
    /// finishing prepares, from the same points by the same code. A
    /// terrain road matches by terrain when the toggle applies to its grid
    /// in `world` ([`Self::by_terrain_in`]); a scatter road never does.
    /// `None` without a road, or with a road style chosen
    /// ([`Self::styled_road`]); the refusal of a brush press without a
    /// usable choice.
    pub fn road_stroke(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
        expected: [u8; 32],
        generation: u64,
    ) -> Option<Result<Stroke, ToolError>> {
        if self.road_style.is_some() {
            return None;
        }
        let road = self.road.as_ref()?;
        let target = match &self.scatter {
            Some(palette) => self.check_road_grid(catalog, road.grid()).and_then(|()| {
                Ok(StrokeTarget::Scatter {
                    palette: palette.clone(),
                    seed: road
                        .seed()
                        .ok_or(ToolError("The road's scatter seed could not be drawn"))?,
                })
            }),
            None => self
                .terrain_value(catalog, road.grid())
                .map(StrokeTarget::Terrain),
        };
        let (_, _, bounds) = catalog.view();
        Some(target.map(|target| {
            let terrain = matches!(target, StrokeTarget::Terrain(_));
            let mut stroke = road.stroke(target, self.brush, expected, generation, bounds);
            if terrain {
                stroke.set_by_terrain(self.by_terrain_in(world, road.grid()));
            }
            stroke
        }))
    }
    /// The styled road the road being drawn records with the chosen road
    /// style: its points; their heights ([`Road::heights`]) for a style
    /// with heights; the style by name; the style's own radius (`null`:
    /// the brush keys do not change a style's width); the road's seed when
    /// the style draws from a palette; the slope check when the style has
    /// heights and Keep walkable applies in `world`
    /// ([`Self::walkable_in`]); and matching by terrain when it applies to
    /// the style's grid ([`Self::by_terrain_in`]). What the preview asks
    /// the engine about and what finishing records, from the same points.
    /// `None` without a road or a road style.
    pub fn styled_road(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
    ) -> Option<Result<StyledRoad, String>> {
        let choice = self.road_style.as_ref()?;
        let road = self.road.as_ref()?;
        Some(self.styled_road_of(road, choice, world, catalog))
    }
    fn styled_road_of(
        &self,
        road: &Road,
        choice: &RoadStyleChoice,
        world: &World,
        catalog: &PreviewCatalog,
    ) -> Result<StyledRoad, String> {
        {
            let style = catalog
                .editing()
                .road_styles
                .get(&choice.name)
                .filter(|style| style.grid == road.grid())
                .ok_or("The road style is unavailable for this grid")?;
            let heights = road.heights(&choice.name, style, catalog.editing().heights)?;
            let seed = if crate::road::draws_palette(style) {
                Some(
                    road.seed()
                        .ok_or("The road's scatter seed could not be drawn")?,
                )
            } else {
                None
            };
            Ok(StyledRoad {
                points: road.points().to_vec(),
                check_walkable: heights.is_some() && self.walkable_in(world),
                heights,
                style: choice.name.clone(),
                radius: None,
                seed,
                by_terrain: self.by_terrain_in(world, &style.grid),
            })
        }
    }
    /// The one action finishing the road prepares: the paint or scatter
    /// action of [`Self::road_stroke`], or with a road style the
    /// [`Action::DrawRoad`] of [`Self::styled_road`]. A road needs two
    /// points. The road stays; the caller ends it once the action is
    /// prepared.
    ///
    /// # Errors
    /// The refusal's words.
    pub fn road_action(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
        expected: [u8; 32],
        generation: u64,
        paused: bool,
    ) -> Result<Action, String> {
        available(paused)?;
        let road = self.road.as_ref().ok_or("No road is being drawn")?;
        if let Some(styled) = self.styled_road(world, catalog) {
            let styled = styled?;
            if road.points().len() < 2 {
                return Err(ROAD_NEEDS_TWO.into());
            }
            return Ok(Action::DrawRoad {
                plane: road.plane().to_owned(),
                layer: road.layer(),
                points: styled.points,
                heights: styled.heights,
                style: styled.style,
                radius: styled.radius,
                seed: styled.seed,
                check_walkable: styled.check_walkable,
                by_terrain: styled.by_terrain,
                expected,
            });
        }
        let stroke = self
            .road_stroke(world, catalog, expected, generation)
            .ok_or("No road is being drawn")??;
        if road.points().len() < 2 {
            return Err(ROAD_NEEDS_TWO.into());
        }
        Ok(stroke.into_action()?)
    }
    /// Take away the road's last point. Returns whether a road is left: the
    /// last point taken away ends it.
    pub fn pop_road_point(&mut self) -> bool {
        if self.road.as_mut().is_some_and(|road| !road.pop()) {
            self.road = None;
        }
        self.road.is_some()
    }
    /// End the road without preparing anything; whether one was drawn.
    pub fn drop_road(&mut self) -> bool {
        self.road.take().is_some()
    }
    /// A terrain or palette of another grid ends the road: its points are
    /// tiles of its own grid's cell mask.
    fn retire_road_of_other_grid(&mut self, grid: &str) {
        if self.road.as_ref().is_some_and(|road| road.grid() != grid) {
            self.road = None;
        }
    }
}

/// The selected object, when it is one whose portal the catalog lets the
/// author edit: a top-level object of the active view whose prototype's
/// grant has `portal: true`.
fn portal_object<'s>(
    world: &World,
    catalog: &PreviewCatalog,
    selection: Option<&'s SelectionKey>,
) -> Result<&'s str, ToolError> {
    let Some(SelectionKey::Object { uid }) = selection else {
        return Err(ToolError("Select an object first"));
    };
    if !catalog.can_edit_portal(world, uid) {
        return Err(ToolError(
            "The catalog does not allow editing this object's portal (editing.objects portal)",
        ));
    }
    Ok(uid)
}

/// Whether the active view's plane defines anchor `anchor`.
fn defined_anchor(world: &World, catalog: &PreviewCatalog, anchor: &str) -> bool {
    world
        .planes()
        .get(catalog.view().0)
        .is_some_and(|source| source.anchors.contains_key(anchor))
}

/// The selected tile, when anchor editing is granted and it is a tile of the
/// active view.
fn anchor_target(
    catalog: &PreviewCatalog,
    selection: Option<&SelectionKey>,
) -> Result<[i64; 2], ToolError> {
    if !catalog.editing().anchors.edit {
        return Err(ToolError(
            "The catalog does not allow editing anchors (editing.anchors.edit)",
        ));
    }
    match selection {
        Some(SelectionKey::Cell {
            plane, layer, x, y, ..
        }) if catalog.tile_in_active_view(plane, *layer, *x, *y) => Ok([*x, *y]),
        _ => Err(ToolError("Select a tile of the view first")),
    }
}

/// Why the tools refuse an edit while editing is paused.
pub const EDITING_PAUSED: &str = "Editing is paused";

/// The tools' `paused` gate: `paused` says the caller cannot edit now. A
/// caller whose session cannot prepare an edit for a reason of its own
/// ([`crate::Session::prepare_refusal`]) refuses it in that reason's words
/// before asking the tools.
fn available(paused: bool) -> Result<(), ToolError> {
    if paused {
        Err(ToolError(EDITING_PAUSED))
    } else {
        Ok(())
    }
}

/// The inspected object and its snapshot, when the catalog grants editing
/// its order: the grant and view of a deletion.
fn orderable<'a>(inspector: &'a Inspector<'_>) -> Result<(&'a str, &'a SnapshotStamp), ToolError> {
    match (&inspector.selection, inspector.stamp.as_ref()) {
        (
            Some(SelectionSummary::Object {
                uid,
                deletable: true,
                ..
            }),
            Some(stamp),
        ) => Ok((uid, stamp)),
        (Some(SelectionSummary::Object { .. }), _) => Err(ToolError(
            "The catalog does not allow changing the order of this object's type",
        )),
        _ => Err(ToolError("Select an object to change its order")),
    }
}

/// The looks an object of `proto` can be given (ADR 0025), in the order the
/// desktop lists them: its mix `default` (`None`), its other mixes, then
/// each variant for good, by id. Empty for a prototype without variants.
pub fn looks(world: &World, proto: &str) -> Vec<Option<VariantChoice>> {
    let Some(variants) = world.variants(proto) else {
        return Vec::new();
    };
    let mixes = variants.mixes().keys().filter(|id| *id != DEFAULT_MIX);
    std::iter::once(None)
        .chain(mixes.map(|id| Some(VariantChoice::Mix(id.clone()))))
        .chain(
            variants
                .variants()
                .keys()
                .map(|id| Some(VariantChoice::Variant(id.clone()))),
        )
        .collect()
}

/// Authoritative enum/reference options, bounded like inspector input.
pub fn field_choices<'a>(inspector: &'a Inspector<'_>, field: &str) -> Vec<&'a str> {
    let Some(row) = inspector
        .rows
        .iter()
        .find(|r| r.name == field && r.editable)
    else {
        return Vec::new();
    };
    match &row.spec.field_type {
        FieldType::String { values, .. } => values
            .iter()
            .take(MAX_CHOICES)
            .map(String::as_str)
            .collect(),
        FieldType::Reference { target } => inspector
            .world
            .definitions()
            .keys()
            .filter(|(t, _)| t == target)
            .take(MAX_CHOICES)
            .map(|(_, id)| id.as_str())
            .collect(),
        FieldType::Boolean => vec!["true", "false"],
        _ => Vec::new(),
    }
}

fn parse_scalar(
    kind: &FieldType,
    text: &str,
    inspector: &Inspector<'_>,
) -> Result<Value, ToolError> {
    match kind {
        FieldType::Boolean => match text {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            _ => Err(ToolError("Enter true or false")),
        },
        FieldType::Integer { minimum, maximum } => {
            let value = text
                .parse::<i64>()
                .map_err(|_| ToolError("Enter an integer"))?;
            if value < *minimum || value > *maximum {
                return Err(ToolError("Integer is outside schema range"));
            }
            Ok(Value::from(value))
        }
        FieldType::Number { minimum, maximum } => {
            let value = text
                .parse::<f64>()
                .map_err(|_| ToolError("Enter a finite number"))?;
            if !value.is_finite() || value < *minimum || value > *maximum {
                return Err(ToolError("Number is non-finite or outside schema range"));
            }
            Ok(Value::from(value))
        }
        FieldType::String {
            maximum_length,
            values,
        } => {
            if text.chars().count() > *maximum_length
                || (!values.is_empty() && !values.contains(text))
            {
                return Err(ToolError(
                    "String exceeds schema length or is not an allowed choice",
                ));
            }
            Ok(Value::String(text.into()))
        }
        FieldType::Reference { target } => {
            if !inspector
                .world
                .definitions()
                .contains_key(&(target.clone(), text.into()))
            {
                return Err(ToolError(
                    "Reference does not name an authoritative definition",
                ));
            }
            Ok(Value::String(text.into()))
        }
        FieldType::Json | FieldType::List { .. } | FieldType::Object { .. } => {
            Err(ToolError("Structured fields are read-only"))
        }
    }
}
