// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Application composition for the bounded provisioned Linux prototype.
use crate::workspace_ui::{Control, Hit, Rect, WorkspaceUi};
use sdl3::{
    event::{Event, WindowEvent},
    keyboard::Keycode,
    mouse::MouseButton,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use tilewright_editor_commands::History;
use tilewright_editor_document::{WorldDocument, terminal_field, terminal_safe};
use tilewright_editor_preview::{
    PickMask, PreparedPreview, PreviewLimits, SelectionKey, ViewSpec, loader,
};
use tilewright_editor_recovery::{DurableRecovery, RecoveryLimits};
use tilewright_editor_ui::brush::StrokeTarget;
use tilewright_editor_ui::inspector::{self, SelectionSummary};
use tilewright_editor_ui::line_stroke::{self, LineShape};
use tilewright_editor_ui::road::{BuiltRoad, RoadGrade, RoadMemory, StyledEnd};
use tilewright_editor_ui::stack_order::StackMove;
use tilewright_editor_ui::tools::{
    self, PortalStep, SculptTool, TerrainRule, ToolMode, ToolState, ZoneChoice,
};
use tilewright_editor_ui::{Action, Session, SessionPhase};
use tilewright_editor_ui::{anchors, heights, movement, portals, zones};
use tilewright_render_api::{
    BackendPreference, FrameOutput, RenderRequest, Renderer, TargetDescriptor, TargetKind,
};
use tilewright_render_testkit::{ReferenceRenderer, offscreen_target};
use tilewright_render_wgpu::WgpuRenderer;
use tilewright_scene::SemanticId;
use tilewright_source::{SourceRoot, VariantChoice};

const HELP: &str = "Select / Move / Terrain / Place (P) / Zone (N) / Anchor (K) / Sculpt (U) | / filters the palette | click a tile places | Stamp in Place: R turns, M mirrors | Facing in Place: R turns it | Look in Place: V changes it | View row turns an isometric view | C copies an area in Place, Esc drops the copy | Erase objects in Place: drag erases | Scatter in Place: drag spreads objects | Delete removes selection | PgUp PgDn Home End order it in its stack | drag paints | [ ] brush size | B brush shape | F brush, fill, replace or road | Road: click points, Enter builds it, Backspace removes a point, Esc drops it | L flattens, E smooths the last road | O shows zones and badges | H shows heights | Sculpt: F raise, lower, flatten or smooth, 1 or 8 step (raise and lower) | Zone list: name, parent, new, delete | Anchors: new, move, delete | Object portal: anchor, tile, typed, clear | every edit saves at once | Z undo | Y redo | R reopen (not while stamping or facing) | WASD pan | +/- zoom | Q quit";
/// Status when an overlay is wanted but the cells' places in the World's
/// draw order could not be computed for this view.
const OVERLAY_UNAVAILABLE: &str = "Zone overlay and stroke preview unavailable for this view.";
const HEIGHTS_UNAVAILABLE: &str = "Height tint unavailable for this view.";
const HEIGHTS_AND_OVERLAY_UNAVAILABLE: &str =
    "Height tint, zone overlay and stroke preview unavailable for this view.";
/// The desktop's indication while the catalog contains project art.
const PROJECT_ART_LABEL: &str = "Project art loaded";
const STROKE_INTERRUPTED: &str = "Brush stroke ended before release; nothing was prepared.";
/// The Road rule's words: Esc dropped the road; a mode, rule or grid change
/// ended it; a key that edits was refused while it is drawn; a
/// click that hit no tile of the view.
const ROAD_DROPPED: &str = "Road dropped; nothing was prepared.";
const ROAD_ENDED_BY_MODE: &str = "Road dropped: the mode changed; nothing was prepared.";
const ROAD_ENDED_BY_RULE: &str = "Road dropped: the rule changed; nothing was prepared.";
const ROAD_ENDED_BY_GRID: &str = "Road dropped: the grid changed; nothing was prepared.";
const ROAD_IN_PROGRESS: &str = "Finish the road with Enter or drop it with Esc first.";
/// Grade road's refusal with no remembered road, and the line above its
/// rows: a road is remembered only from its publication until the next
/// other change, Undo or Redo.
pub(crate) const GRADE_NO_ROAD: &str = "Grade road needs a road built since the last other change, Undo or Redo: draw one with the Road rule and press Enter.";
pub(crate) const GRADE_NO_ROAD_ROW: &str = "Grading: no road since last edit";
/// Why Keep walkable is unavailable without movement limits, and its row
/// then.
pub(crate) const WALKABLE_UNAVAILABLE: &str = "Keep walkable needs movement limits in the World profile (movement.max_step): without them there is no step to keep.";
pub(crate) const WALKABLE_UNAVAILABLE_ROW: &str = "Keep walkable: no movement";
/// Why J does nothing while Cliff is chosen, and its row then.
pub(crate) const WALKABLE_NOT_FOR_CLIFF: &str = "Keep walkable is not for Cliff: a cliff's drop is what it draws, so it is never clamped or checked; the toggle is unchanged.";
pub(crate) const WALKABLE_NOT_FOR_CLIFF_ROW: &str = "Keep walkable: not for Cliff";
/// Why Match by terrain (G) is refused outside Terrain mode.
pub(crate) const MATCH_TERRAIN_MODE: &str = "Match by terrain is Terrain mode's: press T first.";
/// Why Match by terrain (G) is refused when the World profile has no
/// terrain transitions.
pub(crate) const MATCH_TERRAIN_NO_TRANSITIONS: &str = "Match by terrain needs terrain transitions in the World profile (transitions): without them there is no terrain to match.";

/// Why Match by terrain (G) is refused when the chosen terrain is not of
/// the terrain layer, grid `layer`, or no terrain value is chosen.
pub(crate) fn match_terrain_elsewhere(layer: &str) -> String {
    format!(
        "Match by terrain applies only on the terrain layer, grid {layer}: choose a terrain value or Empty row of {layer} first."
    )
}
const ROAD_OFF_VIEW: &str =
    "Road points are tiles of the view: no tile under the pointer, so no point was added.";

type Result<T> = std::result::Result<T, String>;

#[path = "animation_view.rs"]
mod animation_view;
#[path = "area_erase_view.rs"]
mod area_erase_view;
#[path = "capture_view.rs"]
mod capture_view;
#[path = "favourites_view.rs"]
mod favourites_view;
#[path = "layers_view.rs"]
mod layers_view;
#[path = "look_view.rs"]
mod look_view;
#[path = "road_style_view.rs"]
mod road_style_view;
#[path = "rotation_view.rs"]
mod rotation_view;
#[path = "scatter_view.rs"]
mod scatter_view;
#[path = "stack_view.rs"]
mod stack_view;
#[path = "still_press.rs"]
mod still_press;
#[path = "transition_view.rs"]
mod transition_view;
type UiRows = Vec<(String, Option<Control>, bool, bool)>;

/// The rows `[from, from + shown)` whose thumbnails a frame loads, of
/// `rows` rows scrolled to `scroll` in a panel `height` high: one more than
/// fit at the smallest row height (text, palette or zone rows), from the
/// scroll as the rows will clamp it, never past the last rows that fill the
/// panel, which these include.
fn thumbnail_window(scroll: usize, rows: usize, height: u32) -> (usize, usize) {
    let smallest = TEXT_ROW_HEIGHT.min(PALETTE_ROW_HEIGHT).min(ZONE_ROW_HEIGHT);
    let shown = usize::try_from(height / (smallest + ROW_GAP) + 1).unwrap_or(usize::MAX);
    (scroll.min(rows.saturating_sub(shown)), shown)
}

/// The prototype a palette row shows, if it shows one, and the variant of
/// it when the row is that variant's (ADR 0025). A mix has no one picture.
fn row_prototype(control: Option<&Control>) -> Option<(&str, Option<&str>)> {
    match control {
        Some(
            Control::PlacePalette(proto)
            | Control::Palette {
                prototype: proto, ..
            },
        ) => Some((proto, None)),
        Some(Control::Look { proto, look } | Control::ObjectLook { proto, look }) => match look {
            Some(VariantChoice::Variant(variant)) => Some((proto, Some(variant))),
            _ => None,
        },
        _ => None,
    }
}
/// A sidebar row's swatch colour and the outline around it.
type RowSwatch = (Option<[f32; 4]>, Option<[f32; 4]>);
/// The actor of every transaction the desktop app prepares, unless the
/// helper's `--actor human:<name>` names the person.
const ACTOR: &str = "editor:prototype";
const PERSON_PREFIX: &str = "human:";
/// The refusal of the Turn and Mirror controls in a blocked session.
const STAMP_BLOCKED: &str =
    "Editing is blocked: nothing can be placed, so the stamp stays as it is.";
const NOTHING_TO_PLACE: &str = "Place is unavailable: the catalog grants no prototype to place.";
/// The refusal of Sculpt mode (U) under a catalog without
/// `editing.heights`; its sidebar row is then not shown.
const NOTHING_TO_SCULPT: &str =
    "Sculpt is unavailable: the catalog does not grant height editing (editing.heights).";
/// Sidebar row heights and the gap between rows, in logical pixels. Place
/// palette rows are taller so their thumbnails stay legible.
const TEXT_ROW_HEIGHT: u32 = 26;
const PALETTE_ROW_HEIGHT: u32 = 40;
const ROW_GAP: u32 = 2;
/// Zone legend and palette rows and anchor list rows: compact, so an id, a
/// display name and a tile count, or an id, a place and a portal count, fit
/// on one line in the smaller type.
const ZONE_ROW_HEIGHT: u32 = 22;
/// Shown with every zone management row set: ids cannot be changed later.
const ZONE_IDS_FIXED: &str = "Zone ids are fixed once created";
/// Most zone properties listed, read-only, in the zone inspector.
const MAXIMUM_PROPERTY_ROWS: usize = 8;
/// Shown with the anchor editing rows: ids cannot be changed in this
/// version, and how to get the effect of a rename instead.
const ANCHOR_IDS_FIXED: &str = "Anchor ids are fixed in this version";
const ANCHOR_RENAME_HINT: [&str; 2] =
    ["To rename: create a new anchor", "and retarget its portals"];
/// The badge legend rows of Anchor mode; each carries its badge's colour.
const ANCHOR_LEGEND: &str = "Light badge: anchor";
const PORTAL_LEGEND: &str = "Dark badge: portal object";
/// The widest a toolbar button gets, whatever its label measures.
const TOOLBAR_BUTTON_MAXIMUM: u32 = 96;
/// Most anchors listed for one selected tile.
const MAXIMUM_TILE_ANCHORS: usize = anchors::MAXIMUM_TILE_ANCHORS;
/// Most anchors in Anchor mode's list, like the zone list.
const MAXIMUM_LISTED_ANCHORS: usize = tilewright_editor_ui::inspector::MAX_CHOICES;
const NO_PALETTE_MATCH: &str = "No prototype matches the filter.";
const FILTER_PLACEHOLDER: &str = "Filter types: click or press /";
const FILTER_HINT: &str = "Enter keeps the filter / Esc clears it";
/// Seed of the deterministic uids the scripted demonstration places with.
const DEMO_UID_SEED: u64 = 0x5eed_0b1e_c7ed_0001;
/// The empty tile of the neutral sample the scripted demonstration places on.
const DEMO_PLACE_TILE: (i64, i64) = (6, 1);
/// The palette filter the scripted demonstration types, and the empty tile
/// it places the one matching prototype on.
const DEMO_FILTER: &str = "A";
const DEMO_SEARCH_TILE: (i64, i64) = (2, 1);
/// Press and drag cells of the scripted stroke-preview capture, across
/// grass and the sand the demonstration paints with.
const DEMO_STROKE: [[i64; 2]; 2] = [[1, 2], [5, 2]];
/// The cells the scripted fill and replace previews hover: grass, filled
/// with sand, then sand, replaced with grass.
const DEMO_FILL: [[i64; 2]; 2] = [[1, 1], [5, 1]];
/// Press and drag cells of the scripted scatter stroke: with a 3x3 brush it
/// covers most of the neutral sample's grass columns, `x` 0 to 3.
const DEMO_SCATTER: [[i64; 2]; 2] = [[1, 1], [2, 4]];
/// The points of the scripted road, clicked in this order with a one-cell
/// brush: across the grass columns and down beside the sand.
const DEMO_ROAD: [[i64; 2]; 3] = [[0, 1], [3, 1], [3, 5]];

/// Press and drag cells of the scripted zone stroke: down open meadow onto
/// the neutral sample's path row.
const DEMO_ZONE_STROKE: [[i64; 2]; 2] = [[5, 0], [5, 5]];
/// The scripted zone management: the zone whose display name it edits and
/// under which it creates a zone, the new name, the new zone's id and name,
/// and the open meadow tile it paints with the new zone.
const DEMO_RENAMED_ZONE: &str = "meadow";
const DEMO_ZONE_NAME: &str = "Open meadow";
const DEMO_NEW_ZONE: &str = "meadow.grove";
const DEMO_NEW_ZONE_NAME: &str = "Grove";
const DEMO_NEW_ZONE_TILE: [i64; 2] = [2, 4];
/// The scripted anchor editing: the new anchor's id, the tile it is created
/// on and the tile it moves to, and the sample's anchor a portal names.
const DEMO_NEW_ANCHOR: &str = "camp";
const DEMO_ANCHOR_TILE: [i64; 2] = [2, 3];
const DEMO_ANCHOR_MOVE: [i64; 2] = [3, 4];
const DEMO_NAMED_ANCHOR: &str = "arrival";
/// The scripted portal editing: the gate retargeted to another anchor, the
/// gate whose target is picked by click and then cleared, and the tile
/// picked.
const DEMO_RETARGETED_GATE: &str = "gate_east";
const DEMO_TARGET_ANCHOR: &str = "lookout";
const DEMO_PICKED_GATE: &str = "gate_west";
const DEMO_PORTAL_TILE: [i64; 2] = [4, 3];

/// The zones of the in-view tiles for one World revision and frame.
struct ZoneView {
    key: ([u8; 32], u64),
    tiles: Vec<([i64; 2], String)>,
}

/// The anchor and portal facts the sidebar and the badges show, for one
/// shown World: computed once per rebuild (the shown World changes only
/// then) instead of scanning the World on every redraw.
#[derive(Clone, Debug, Default)]
struct AnchorView {
    /// The source revision of the shown World these facts are for.
    key: [u8; 32],
    /// For each anchor of the view's plane that a portal names, the objects
    /// whose portals name it, described for one sidebar row each.
    named: std::collections::BTreeMap<String, Vec<String>>,
    /// The view's tiles that hold an anchor, and those that hold an object
    /// with a portal.
    anchor_tiles: std::collections::BTreeSet<[i64; 2]>,
    portal_tiles: std::collections::BTreeSet<[i64; 2]>,
}
impl AnchorView {
    /// The facts of the shown World, the portal badges leaving out the
    /// objects of the `hidden` render layers, which are not drawn.
    fn of(
        world: &tilewright_source::World,
        catalog: &tilewright_editor_preview::PreviewCatalog,
        hidden: &std::collections::BTreeSet<String>,
    ) -> Self {
        let plane = catalog.view().0;
        let mut named = std::collections::BTreeMap::<String, Vec<String>>::new();
        for holder in anchors::portals(world) {
            if let anchors::Target::Anchor {
                plane: target,
                anchor,
            } = holder.target
                && target == plane
            {
                named
                    .entry(anchor.to_owned())
                    .or_default()
                    .push(anchors::describe_holder_short(&holder));
            }
        }
        Self {
            key: world.source_digest(),
            named,
            anchor_tiles: anchors::view_anchors(world, catalog)
                .into_iter()
                .map(|(_, at)| at)
                .collect(),
            portal_tiles: anchors::view_portal_tiles_shown(world, catalog, hidden),
        }
    }
    /// How many portals name anchor `id` of the view's plane.
    fn count(&self, id: &str) -> usize {
        self.named.get(id).map_or(0, Vec::len)
    }
}

/// A sidebar row whose text names a zone id or terrain value that must stay
/// distinguishable however narrow the sidebar is: fitted when the sidebar is
/// laid out (see `workspace_render::fit_id`).
enum IdText {
    /// The first `(prefix, suffix)` around `id` that fits; else the last
    /// one's prefix with the id elided in the middle.
    Id {
        id: String,
        variants: Vec<(String, String)>,
    },
    /// `Path: ` and the zone chain, its last zone kept whole.
    Path(Vec<String>),
}

/// The rows to fit, by their index among the sidebar's rows.
type Fits = Vec<(usize, IdText)>;

/// Which granted edit a scripted selection needs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Capability {
    Move,
    Field,
    Delete,
}

/// The cells a fill or replace from the hovered cell would change: the
/// engine's own answer ([`Session::fill_changes`]) for `action`, computed
/// for frame `frame` and session generation `generation` (which moves with
/// every published change).
struct FillPreview {
    frame: u64,
    generation: u64,
    action: Action,
    changes: std::result::Result<Vec<[i64; 2]>, String>,
}

/// What a running sculpt stroke's release would do, from the engine's own
/// plan ([`tilewright_editor_ui::sculpt::plan`],
/// [`tilewright_editor_ui::sculpt::flatten_plan`] or
/// [`tilewright_editor_ui::sculpt::smooth_plan`] through
/// `Session::stroke_changes`) on the committed World.
struct SculptPreview {
    /// The stroke's signed amount, its flatten target, or smooth.
    goal: SculptGoal,
    /// How many cells the stroke covers.
    covered: usize,
    /// Whether the release keeps the edit walkable (the stroke's action's
    /// `walkable`), so the plan is the clamped one.
    walkable: bool,
    /// The cells the release changes, or the engine's refusal.
    plan: std::result::Result<SculptCounts, String>,
}

/// One cached plan of a height stroke: everything the engine's answer
/// depends on, and the answer.
struct StrokePlan {
    /// The session generation (it moves with every prepared, cancelled or
    /// published change), the committed revision, the active view and the
    /// height range.
    generation: u64,
    revision: [u8; 32],
    view: (String, i32, [i64; 4]),
    heights: Option<tilewright_editor_preview::HeightGrant>,
    /// The stroke: where, what, whether kept walkable, and its cells.
    plane: String,
    layer: i32,
    target: StrokeTarget,
    walkable: bool,
    cells: Vec<[i64; 2]>,
    changes: std::result::Result<Vec<[i64; 2]>, tilewright_editor_ui::SessionError>,
}

/// What a sculpt stroke records: a raise or lower's signed amount, a
/// flatten's target, sampled at the press, or a smooth's kernel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SculptGoal {
    Amount(i32),
    Target(i32),
    Kernel(u32),
}

/// The covered cells of a sculpt stroke the engine would not refuse: those
/// it changes, those it leaves out where they are (at or beyond the end of
/// the range the amount moves toward, already at the flatten target, or
/// already even for a smooth), and those in chunks that do not exist (left
/// out too).
struct SculptCounts {
    changes: Vec<[i64; 2]>,
    at_end: usize,
    missing: usize,
    /// Cells the tool's own rule changes that keeping the edit walkable
    /// holds at their height; 0 without it.
    held: usize,
    /// The changes whose tiles this view does not draw, so no mark shows
    /// them (a height far outside the range); the release writes them too.
    undrawn: Vec<[i64; 2]>,
}

impl SculptPreview {
    /// The status line: what the release would change and leave out, or
    /// the engine's refusal in its own words.
    fn status(&self) -> String {
        let cells = if self.covered == 1 { "cell" } else { "cells" };
        let (mut head, end) = match self.goal {
            SculptGoal::Amount(amount) => (
                format!(
                    "{} {} {cells} by {}",
                    if amount > 0 { "Raising" } else { "Lowering" },
                    self.covered,
                    amount.unsigned_abs()
                ),
                if amount > 0 {
                    "at or above the top"
                } else {
                    "at or below the bottom"
                },
            ),
            SculptGoal::Target(target) => (
                format!("Flattening {} {cells} to {target}", self.covered),
                "already there",
            ),
            SculptGoal::Kernel(_) => (
                format!("Smoothing {} {cells}", self.covered),
                "already even",
            ),
        };
        if self.walkable {
            head.push_str(" (kept walkable)");
        }
        match &self.plan {
            Err(reason) => format!("{head} refused: {reason}"),
            Ok(counts) => {
                let left: Vec<String> = [
                    (counts.at_end, end),
                    (counts.missing, "without a chunk"),
                    (counts.held, "held to keep it walkable"),
                ]
                .into_iter()
                .filter(|(count, _)| *count > 0)
                .map(|(count, what)| format!(", {count} {what}"))
                .collect();
                let left = left.concat();
                let undrawn = match counts.undrawn.len() {
                    0 => String::new(),
                    count => format!(", {count} not drawn at this view"),
                };
                format!(
                    "{head}, {} to change{undrawn}{left}; release to apply.",
                    counts.changes.len()
                )
            }
        }
    }
}

/// What a running Ramp or Cliff gesture's release would do, from the
/// engine's own plan ([`Session::ramp_changes`] or
/// [`Session::cliff_changes`]) on the committed World: the action the
/// release would record, or why there is none yet (a ramp's end height or
/// a cliff's bottom, sampled for the tile the pointer is on now), and the
/// cells it changes, or the engine's refusal.
struct LinePreview {
    from: [i64; 2],
    to: [i64; 2],
    radius: u16,
    shape: LineShape,
    /// A ramp's end height, sampled at the far end now, or a cliff's
    /// bottom, sampled just across the line; or why there is none.
    far_height: std::result::Result<i32, String>,
    /// The cells the release changes, or the refusal.
    plan: std::result::Result<Vec<[i64; 2]>, String>,
    /// The changes whose tiles this view does not draw.
    undrawn: Vec<[i64; 2]>,
}

/// A cliff's low side in the status line and the sidebar, with the ADR's
/// convention spelled out: seen from the press looking toward the release.
fn side_words(side: tilewright_editor_ui::cliff::Side) -> &'static str {
    match side {
        tilewright_editor_ui::cliff::Side::Left => "left of the drag",
        tilewright_editor_ui::cliff::Side::Right => "right of the drag",
    }
}

impl LinePreview {
    /// The status line: what the release would record and change, or why
    /// it would be refused, in the engine's or the sample's words.
    fn status(&self) -> String {
        let [fx, fy] = self.from;
        let [tx, ty] = self.to;
        let point = self.from == self.to;
        let head = match self.shape {
            LineShape::Ramp {
                from_height,
                check_walkable,
            } => {
                let head = format!("Ramp from ({fx}, {fy}) at {from_height}");
                if point {
                    return format!("{head}: drag to where it ends, then release.");
                }
                let walkable = if check_walkable {
                    " (checked walkable)"
                } else {
                    ""
                };
                match &self.far_height {
                    Ok(to_height) => format!(
                        "{head} to ({tx}, {ty}) at {to_height}, radius {}{walkable}",
                        self.radius
                    ),
                    _ => format!("{head} to ({tx}, {ty})"),
                }
            }
            LineShape::Cliff { top, drop } => {
                if point {
                    return format!(
                        "Cliff from ({fx}, {fy}), top {top}, low side {}: drag along its edge, then release.",
                        side_words(drop)
                    );
                }
                match &self.far_height {
                    Ok(bottom) => format!(
                        "Cliff from ({fx}, {fy}) to ({tx}, {ty}), top {top}, bottom {bottom}, low side {}, radius {}",
                        side_words(drop),
                        self.radius
                    ),
                    Err(_) => format!(
                        "Cliff from ({fx}, {fy}) to ({tx}, {ty}), top {top}, low side {}",
                        side_words(drop)
                    ),
                }
            }
        };
        match &self.plan {
            Err(reason) => format!("{head} refused: {reason}"),
            Ok(changes) => {
                let undrawn = match self.undrawn.len() {
                    0 => String::new(),
                    count => format!(", {count} not drawn at this view"),
                };
                format!(
                    "{head}, {} to change{undrawn}; release to apply.",
                    changes.len()
                )
            }
        }
    }
}

/// What finishing the road would prepare now: its points, the corridor as
/// the stroke the release of a drag through them would be (or why there is
/// none), and the cells the engine's plan for that stroke changes (or its
/// refusal). Computed from the same stroke [`ToolState::road_action`]
/// finishes, so the preview is what Enter prepares.
///
/// With a road style chosen `styled` holds the styled road and its plan,
/// `changes` the ground cells it paints, and `stroke` is unused.
struct RoadPreview {
    points: Vec<[i64; 2]>,
    stroke: std::result::Result<tilewright_editor_ui::brush::Stroke, String>,
    changes: std::result::Result<Vec<[i64; 2]>, String>,
    styled: Option<road_style_view::StyledPreview>,
}

/// What a click on the hovered cell would put down with the chosen stamp:
/// the action itself (so the preview is what the click prepares), each
/// object's tile in object order (an overflowing one left out) and how many
/// of them fall outside the view.
struct StampPreview {
    grid: String,
    tiles: Vec<[i64; 2]>,
    outside: usize,
    action: Action,
}

/// "1 object" or "N objects".
fn objects_words(count: usize) -> String {
    if count == 1 {
        "1 object".into()
    } else {
        format!("{count} objects")
    }
}

/// The pointer over the map in Terrain mode: where it is, and with the Fill
/// or Replace rule the hovered cell and its preview.
#[derive(Default)]
struct Hover {
    /// The hovered cell and the frame whose exact cell mask it was picked
    /// from.
    cell: Option<(u64, SelectionKey)>,
    /// The exact cell mask hovers are picked from: built once for the
    /// frame it names, on its first hover, like a stroke's `stroke_mask`,
    /// and dropped when the frame is rebuilt or reflowed.
    mask: Option<PickMask>,
    /// How many hover masks were built, for tests: one per frame hovered.
    masks: u64,
    /// The physical pixel the pointer last hovered over the map, so a
    /// rebuilt frame (after an edit, Undo or a pan) picks its hovered cell
    /// again without waiting for the pointer to move.
    pixel: Option<(u32, u32)>,
    /// What the hovered fill would change, computed when the hover, the
    /// rule, the terrain, the World or the frame changes, never per frame.
    preview: Option<FillPreview>,
}

/// The status line's word on the view after a zoom or pan, or after a
/// rebuild that ended a rendering block.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ViewNote {
    /// A zoom or pan was refused because its view cannot be drawn; the view
    /// stayed where it was. `status` is the status line, `reason` the
    /// renderer's own words.
    Refused {
        status: &'static str,
        reason: String,
    },
    /// The view can be drawn again, so editing is possible again.
    Resumed,
    /// The road being drawn was dropped, by Esc or by a change of mode,
    /// rule or grid; the status line says which. The input did apply.
    RoadDropped(&'static str),
    /// A pan stopped at the edge of a held view window; the status line
    /// says what holds it.
    Held(&'static str),
    /// A Layers row showed or hid a render layer; the status line says
    /// which.
    Layer(String),
    /// The View row turned the view (ADR 0022); the status line says how
    /// far it is turned now.
    Turned(String),
    /// A playback row paused, played, stepped or scrubbed the view's
    /// animations (ADR 0023); the status line says the clock.
    Playback(String),
}

/// The status line after a rebuild ended a rendering block.
const VIEW_RESUMED: &str = "The view can be drawn again. Editing is possible again.";
/// The status lines of a refused zoom or pan. The renderer does not say
/// why a view cannot be drawn, so neither do they; the details line says
/// the view stayed where it was.
const ZOOM_IN_REFUSED: &str = "Cannot zoom in: this view cannot be drawn.";
const ZOOM_OUT_REFUSED: &str = "Cannot zoom out: this view cannot be drawn.";
const PAN_REFUSED: &str = "Cannot pan there: this view cannot be drawn.";
/// The status lines of a pan stopped at the edge of a held view window.
pub(super) const HELD_ROAD: &str =
    "The view stays here while a road is drawn: Enter builds it, Esc drops it.";
pub(super) const HELD_COPY: &str =
    "The view stays here while an area is copied: release the drag to move on.";
/// The status line while the view window lies outside the catalog's edit
/// area.
pub(super) const VIEW_ONLY_STATUS: &str =
    "View only: outside the edit area. Pan back to edit; Undo and Redo still work.";

/// What made rendering block editing; each ends differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockCause {
    /// The frame of the session's World at the current view cannot be
    /// prepared: zooming out or panning may lead to one that can.
    View,
    /// The catalog or its art on disk no longer match what the session
    /// loaded: only putting the bytes back helps (or a new session).
    Sources,
    /// The prepared frame could not be composed or presented: the next
    /// rebuild (a zoom or a pan) tries again.
    Present,
}

/// Why rendering blocks editing.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Blocked {
    cause: BlockCause,
    reason: String,
}

impl Blocked {
    fn new(cause: BlockCause, reason: impl std::fmt::Display) -> Self {
        Self {
            cause,
            reason: reason.to_string(),
        }
    }

    /// The status line while blocked.
    fn status(&self) -> &'static str {
        match self.cause {
            BlockCause::View => "Editing paused: this view cannot be drawn.",
            BlockCause::Sources => "Editing paused: catalog or art files changed.",
            BlockCause::Present => "Editing paused: the frame could not be shown.",
        }
    }

    /// The details line that says how the block ends.
    fn remedy(&self) -> &'static str {
        match self.cause {
            BlockCause::View => "Editing resumes once the view can be drawn: zoom out or pan.",
            BlockCause::Sources => {
                "The session's catalog or art files changed on disk. Put them back as the session loaded them, then zoom or pan once to check again; otherwise quit and start a new session."
            }
            BlockCause::Present => {
                "Editing resumes once the frame is shown again: zoom or pan to try again."
            }
        }
    }
}

impl std::fmt::Display for Blocked {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.reason)
    }
}

struct Application {
    session: Session,
    recovery: DurableRecovery,
    evidence: Evidence,
    view: ViewSpec,
    prepared: PreparedPreview,
    tools: ToolState,
    ui: WorkspaceUi,
    notice: Option<String>,
    sidebar_scroll: usize,
    details_scroll: usize,
    /// The catalog art this frame's interface draws besides the World
    /// scene (thumbnails), held for the frame so unloading never takes it
    /// (ADR 0021). Rebuilt by each [`Application::refresh_ui`].
    frame_art: std::cell::RefCell<
        std::collections::BTreeMap<u64, (tilewright_render_world::TextureRef, loader::Art)>,
    >,
    unsupported_runs: usize,
    presented_generation: Option<u64>,
    /// Why editing is blocked by rendering: the frame of the session's World
    /// at the current view could not be prepared (or presented), so what is
    /// shown is not what would be edited. Cleared by the next rebuild that
    /// succeeds. The session's own `SessionPhase::Blocked` is separate.
    blocked: Option<Blocked>,
    /// What the last zoom or pan, or a rebuild that ended a block, has to
    /// say on the status line; cleared by the next rebuild or control.
    view_note: Option<ViewNote>,
    text: tilewright_render_ui::TextSystem,
    displayed_text: Option<crate::workspace_render::EditableGeometry>,
    presented_text_revision: Option<tilewright_editor_ui::text_input::TextRevision>,
    /// The exact cell mask of the frame a running brush stroke samples.
    stroke_mask: Option<PickMask>,
    /// The pointer over the map in Terrain mode, and with the Fill or
    /// Replace rule what it previews.
    hover: Hover,
    /// The engine's plans of the running height stroke, kept while nothing
    /// they depend on changes ([`Application::stroke_plan`]).
    stroke_plans: std::cell::RefCell<Vec<StrokePlan>>,
    /// The engine's plan of the running area erase, kept while nothing it
    /// depends on changes ([`Application::area_erase_plan`]).
    erase_plans: area_erase_view::ErasePlans,
    /// The last styled road plan and how many were made.
    styled_plans: road_style_view::StyledPlans,
    /// How many times the World scene has been prepared. Pointer samples
    /// during a stroke never prepare it; presses, dispatched actions (a
    /// release among them) and view changes do.
    prepared_scenes: u64,
    /// Whether the last composed frame left out the stroke preview because
    /// World, preview and interface together exceeded the scene limits.
    preview_omitted: bool,
    /// The zone of every in-view tile, computed once per redraw for the
    /// legend and the overlay, keyed by the World source revision and the
    /// frame it was computed for.
    zone_view: Option<ZoneView>,
    /// The anchor and portal facts of the shown World, computed when it is
    /// rebuilt.
    anchor_view: Option<AnchorView>,
    /// The scene limits every composed frame must meet: the scene library's
    /// defaults (`SceneLimits::default()`), never queried from the renderer;
    /// tests lower them.
    frame_limits: tilewright_scene::SceneLimits,
    /// The person's favourites (`--palettes-fd`), if the helper passed them.
    favourites: Option<favourites_view::Personal>,
    /// The shared text field's compiler.
    shared_field: crate::shared_field::SharedField,
    /// The last road built, which Grade road flattens or smooths, and the
    /// road the change being dispatched comes from ([`RoadMemory`]); settled by
    /// every dispatch in [`Self::funnel`].
    roads: RoadMemory,
    /// Whether the last saved change was an Undo, so the status line names
    /// Redo as what reverses it.
    undone: bool,
    /// The result preview of a terrain edit on the transitions' terrain
    /// layer: the derived tiles it changes, cached per plan.
    transitions: transition_view::TransitionCache,
    /// Place mode's preview of the hovered placement ([`look_view`]).
    place: look_view::PlaceCache,
    /// The last preview of a running object scatter.
    scatter: scatter_view::ScatterCache,
    /// The Layers row's own state (the hidden layers themselves are
    /// `view.hidden_layers`).
    layers: layers_view::LayersState,
    /// The last clicked spot, what is drawn there, and the selection's
    /// outline (ADR 0024).
    stack: stack_view::StackState,
    /// The last press on a panel, while the pointer rests there.
    last_press: Option<still_press::LastPress>,
    /// The view clock that chooses each animation's frame (ADR 0023); the
    /// clock drawn is `view.clock_millis`.
    playback: animation_view::Playback,
    /// The frame generation and size last logged as presented.
    logged_present: Option<(u64, [u32; 2])>,
}

/// This command is intentionally a deployment seam, not arbitrary recovery-path
/// selection. The trusted provision helper passes fresh separate retained Linux
/// directory descriptors, whose identity/separation receipt it retains.
#[allow(clippy::too_many_lines)] // One linear start-up sequence.
pub fn run(arguments: &[String]) -> Result<()> {
    if !cfg!(target_os = "linux") {
        return Err(
            "checked prototype editing requires Linux; other platforms remain read-only".into(),
        );
    }
    let world = descriptor(arguments, "--world-fd")?;
    let recovery = descriptor(arguments, "--recovery-fd")?;
    let evidence = descriptor(arguments, "--evidence-fd")?;
    if world == recovery || world == evidence || recovery == evidence {
        return Err("provisioned descriptor numbers must be distinct".into());
    }
    let person = actor_argument(arguments)?;
    let reference = arguments.iter().any(|argument| argument == "--reference");
    let demo = arguments.iter().any(|argument| argument == "--demo-script");
    let palettes_root = palettes_argument(arguments, &[&world, &recovery, &evidence], demo)?;
    let font_path = arguments
        .iter()
        .position(|arg| arg == "--font-pack")
        .and_then(|index| arguments.get(index + 1))
        .ok_or("missing --font-pack PATH; use the trusted packaged font pack")?;
    let text = crate::font_pack::load(std::path::Path::new(font_path), &world)?;
    let document = WorldDocument::open_prototype(&world).map_err(|error| error.to_string())?;
    let (catalog, resources) = loader::load(
        document.source(),
        document.world(),
        PreviewLimits::default(),
    )
    .map_err(|error| error.to_string())?;
    let view = catalog.default_view(document.world(), 1280, 800, 1);
    let prepared = loader::prepare_view(
        document.source(),
        document.world(),
        &catalog,
        &resources,
        &view,
        PreviewLimits::default(),
    )
    .map_err(|error| error.to_string())?;
    let actor = tilewright_editor_ui::Actor::new(person).map_err(|error| error.to_string())?;
    let mut session = Session::new(History::new(document), catalog, resources, actor);
    if demo {
        // Scripted evidence is reproducible: its placements get the same uids
        // on every run. Interactive placement uses the OS random source.
        session.set_uid_source(Box::new(tilewright_editor_ui::uid::SeededUidSource::new(
            DEMO_UID_SEED,
        )));
    }
    let recovery = DurableRecovery::from_provisioned_session_root(
        SourceRoot::new(&recovery),
        RecoveryLimits::default(),
    )
    .map_err(|error| error.to_string())?;
    let mut app = Application {
        session,
        recovery,
        evidence: Evidence::new(SourceRoot::new(&evidence))?,
        view,
        prepared,
        tools: ToolState::default(),
        ui: WorkspaceUi::new((1280, 800), (1280, 800)),
        notice: None,
        sidebar_scroll: 0,
        details_scroll: 0,
        frame_art: std::cell::RefCell::default(),
        unsupported_runs: 0,
        presented_generation: None,
        blocked: None,
        view_note: None,
        text,
        displayed_text: None,
        presented_text_revision: None,
        stroke_mask: None,
        hover: Hover::default(),
        stroke_plans: std::cell::RefCell::new(Vec::new()),
        erase_plans: area_erase_view::ErasePlans::default(),
        styled_plans: road_style_view::StyledPlans::default(),
        prepared_scenes: 1,
        preview_omitted: false,
        zone_view: None,
        anchor_view: None,
        frame_limits: tilewright_scene::SceneLimits::default(),
        favourites: None,
        shared_field: crate::shared_field::SharedField::new()?,
        roads: RoadMemory::default(),
        undone: false,
        transitions: transition_view::TransitionCache::default(),
        place: look_view::PlaceCache::default(),
        scatter: scatter_view::ScatterCache::default(),
        layers: layers_view::LayersState::default(),
        stack: stack_view::StackState::default(),
        last_press: None,
        // The scripted demonstration's evidence is reproducible: it starts
        // paused at clock 0. The desktop plays by default (ADR 0023).
        playback: if demo {
            animation_view::Playback::paused()
        } else {
            animation_view::Playback::default()
        },
        logged_present: None,
    };
    if let Some(root) = palettes_root {
        let personal = favourites_view::Personal::open(SourceRoot::new(&root))?;
        println!("{}", terminal_field(&personal.summary()));
        app.favourites = Some(personal);
    }
    println!(
        "{}\n{}",
        HELP,
        terminal_field(app.session.catalog().presentation())
    );
    app.report(false);
    if reference {
        if !demo {
            return Err(
                "reference mode requires --demo-script; it is evidence, not native acceptance"
                    .into(),
            );
        }
        app.demo_all()?;
        return Ok(());
    }
    native(app, demo)
}

/// The session's actor (`--actor human:<name>`, else the fixed one).
fn actor_argument(arguments: &[String]) -> Result<String> {
    let person = match option(arguments, "--actor")? {
        None => ACTOR.to_owned(),
        Some(actor) if actor.starts_with(PERSON_PREFIX) && actor.len() > PERSON_PREFIX.len() => {
            actor
        }
        Some(_) => return Err("--actor takes human:<name>".into()),
    };
    Ok(person)
}

/// The provisioned `palettes/` directory (`--palettes-fd`), distinct from
/// the others. The scripted demonstration makes evidence, which a person's
/// favourites never reach, so it refuses them.
fn palettes_argument(
    arguments: &[String],
    others: &[&PathBuf],
    demo: bool,
) -> Result<Option<PathBuf>> {
    if !arguments.iter().any(|argument| argument == "--palettes-fd") {
        return Ok(None);
    }
    if demo {
        return Err("favourites are personal and never reach evidence: the scripted demonstration runs without --palettes-fd".into());
    }
    let root = descriptor(arguments, "--palettes-fd")?;
    if others.contains(&&root) {
        return Err("provisioned descriptor numbers must be distinct".into());
    }
    Ok(Some(root))
}

/// The value after option `name`, if the option is given.
fn option(arguments: &[String], name: &str) -> Result<Option<String>> {
    match arguments.iter().position(|argument| argument == name) {
        None => Ok(None),
        Some(index) => arguments
            .get(index + 1)
            .cloned()
            .map(Some)
            .ok_or_else(|| format!("missing {name} value")),
    }
}

fn descriptor(arguments: &[String], name: &str) -> Result<PathBuf> {
    let index = arguments
        .iter()
        .position(|argument| argument == name)
        .ok_or_else(|| format!("missing {name}; use tools/provision-prototype.py"))?;
    let value: u32 = arguments
        .get(index + 1)
        .ok_or_else(|| format!("missing {name} value"))?
        .parse()
        .map_err(|_| format!("invalid {name}"))?;
    if value < 3 {
        return Err("provisioned descriptors must not be standard streams".into());
    }
    Ok(PathBuf::from(format!("/proc/self/fd/{value}")))
}

/// Why an edit was refused when the World it prepared cannot be drawn at
/// the current view, for every action kind. Nothing is published.
pub(crate) const UNDRAWABLE_CHANGE: &str =
    "Change refused: it cannot be drawn at this view, so nothing was saved.";

/// What to do after [`UNDRAWABLE_CHANGE`] refused `action`: for a height
/// adjustment, adjust less steeply; for a flatten, flatten to a height
/// nearer the tiles around it; for a smooth, which has no amount to lessen
/// but can leave a stroke's edge steeper, zoom out; for any other edit (or
/// none known), zoom out or pan.
pub(crate) fn undrawable_advice(action: Option<&Action>) -> &'static str {
    match action {
        Some(Action::AdjustHeights { .. }) => "Zoom out, or raise or lower by less.",
        Some(Action::FlattenHeights { .. }) => {
            "Zoom out, or flatten to a height nearer the tiles around it."
        }
        Some(Action::SmoothHeights { .. }) => "Zoom out.",
        _ => "Zoom out or pan and try again.",
    }
}

/// The notice for a change [`UNDRAWABLE_CHANGE`] refused: what to do
/// ([`undrawable_advice`]) and the renderer's own `reason`.
pub(crate) fn undrawable_notice(advice: &str, reason: &str) -> String {
    format!("{UNDRAWABLE_CHANGE} {advice} Renderer: {reason}")
}

impl Application {
    /// Prepares the frame of the session's World at the current view. A
    /// failure blocks editing, since the shown frame is then not the World
    /// an edit would act on; the next rebuild that succeeds (after a zoom or
    /// a pan) ends the block and says so. This is the
    /// one place a rendering block ends.
    fn rebuild(&mut self) -> Result<()> {
        if let Err(blocked) = self.rebuild_inner() {
            let reason = blocked.reason.clone();
            self.blocked = Some(blocked);
            return Err(reason);
        }
        let ended = self.blocked.take().is_some();
        self.view_note = ended.then_some(ViewNote::Resumed);
        if ended {
            // An earlier input's refusal no longer applies; if the input
            // that ended the pause failed itself, its notice follows.
            self.notice = None;
        }
        Ok(())
    }

    /// A zoom or pan: `change` moves the camera and the frame is rebuilt. A
    /// view that cannot be drawn is refused rather than blocking editing:
    /// the camera goes back to the last good view, whose frame is prepared
    /// again, and the status line says `refused`. While editing is already
    /// blocked the change is kept whatever happens, so the person can step
    /// out of a view that cannot be drawn one zoom or pan at a time.
    fn change_view(
        &mut self,
        change: impl FnOnce(&mut tilewright_render_world::Camera),
        refused: &'static str,
    ) -> Result<()> {
        // The newest input: an earlier refusal's notice no longer applies.
        self.notice = None;
        let previous = self.view.camera;
        let bounds = self.view.bounds;
        let selection = self.session.selection().cloned();
        change(&mut self.view.camera);
        // While the window is held the camera's centre stays over it, so the
        // camera and the window never part.
        let held = self
            .held_by()
            .filter(|_| self.clamp_to_window(previous.center));
        self.follow_camera();
        if self.blocked.is_some() {
            self.rebuild()?;
            return Ok(());
        }
        if let Err(blocked) = self.rebuild_inner() {
            // The camera, the window and a selection the moved window
            // dropped go back to what they were before the pan.
            self.view.camera = previous;
            if self.view.bounds != bounds && self.session.move_view(bounds).is_ok() {
                self.set_view_bounds(bounds);
            }
            self.rebuild()?;
            self.session.restore_selection(selection);
            self.view_note = Some(ViewNote::Refused {
                status: refused,
                reason: blocked.reason,
            });
            return Ok(());
        }
        self.view_note = held.map(ViewNote::Held);
        Ok(())
    }

    /// Whether the view window stays where it is: while a road is drawn or
    /// a Copy area is dragged. A pan then moves the camera only up to
    /// the window's edge ([`Self::clamp_to_window`]). A pan ends a stroke,
    /// a draft or a portal step itself, so they do not hold it.
    fn view_held(&self) -> bool {
        self.held_by().is_some()
    }

    /// What holds the view window, as the status line says it.
    fn held_by(&self) -> Option<&'static str> {
        if self.tools.road().is_some() {
            Some(HELD_ROAD)
        } else if self.capture_dragging() {
            Some(HELD_COPY)
        } else {
            None
        }
    }

    /// The moving view window: of the windows the size of the catalog's
    /// view that tile the plane from it, the one under the camera's centre
    /// ([`tilewright_editor_preview::follow_camera`]). Only a pan moves it:
    /// the camera's centre is always over the window (a held window clamps
    /// the pan), so nothing else needs to.
    fn follow_camera(&mut self) {
        if self.view_held() {
            return;
        }
        let bounds = tilewright_editor_preview::follow_camera(
            self.session.catalog().home_bounds(),
            self.view.camera.center,
        );
        if bounds != self.view.bounds && self.session.move_view(bounds).is_ok() {
            self.set_view_bounds(bounds);
        }
    }

    /// Keeps the camera's centre over the window: on an axis where it
    /// left, it goes back to `previous`. Whether it had to.
    fn clamp_to_window(&mut self, previous: [f64; 2]) -> bool {
        let bounds = self.view.bounds;
        let mut clamped = false;
        for axis in 0..2 {
            let tile = self.view.camera.center[axis].floor();
            #[allow(clippy::cast_precision_loss)]
            let inside =
                tile >= bounds[axis] as f64 && tile < bounds[axis] as f64 + bounds[axis + 2] as f64;
            if !inside {
                self.view.camera.center[axis] = previous[axis];
                clamped = true;
            }
        }
        clamped
    }

    /// Takes the session's moved view as the frame's.
    fn set_view_bounds(&mut self, bounds: [i64; 4]) {
        self.view.bounds = bounds;
    }

    fn rebuild_inner(&mut self) -> std::result::Result<(), Blocked> {
        let view = |error: String| Blocked::new(BlockCause::View, error);
        self.presented_generation = None;
        self.interrupt_stroke();
        self.hover.cell = None;
        self.hover.mask = None;
        self.tools.cancel();
        self.session
            .invalidate_frame()
            .map_err(|error| view(error.to_string()))?;
        self.view.frame_revision = self.session.generation();
        loader::revalidate(
            self.session.history().document().source(),
            self.session.catalog(),
            self.session.resources(),
            PreviewLimits::default(),
        )
        .map_err(|error| {
            // Reopen is refused while rendering blocks editing, and would not
            // help: the remedy line says what does.
            let reason = error.to_string();
            let reason = reason.strip_suffix("; reopen required").unwrap_or(&reason);
            Blocked::new(BlockCause::Sources, reason)
        })?;
        // A chosen zone the shown World no longer defines (deleted, or its
        // creation undone) is no longer chosen.
        self.tools
            .revalidate_zones(self.session.world(), self.session.catalog());
        self.tools
            .revalidate_anchors(self.session.world(), self.session.catalog());
        self.anchor_view = Some(AnchorView::of(
            self.session.world(),
            self.session.catalog(),
            &self.view.hidden_layers,
        ));
        self.prepare_scene().map_err(view)
    }

    /// The one place the interactive World scene is prepared.
    fn prepare_scene(&mut self) -> Result<()> {
        self.prepared = loader::prepare_view(
            self.session.history().document().source(),
            self.session.world(),
            self.session.catalog(),
            self.session.resources(),
            &self.view,
            PreviewLimits::default(),
        )
        .map_err(|error| error.to_string())?;
        self.prepared_scenes += 1;
        self.refresh_stack();
        Ok(())
    }

    fn reflow(&mut self) -> Result<()> {
        self.presented_generation = None;
        self.interrupt_stroke();
        self.hover.cell = None;
        self.hover.mask = None;
        self.prepare_scene()
    }

    /// The refusal of every input that edits, picks or prepares while
    /// rendering pauses editing, in the pause's own words.
    pub(super) fn refuse_while_paused(&self) -> Result<()> {
        match &self.blocked {
            Some(reason) => Err(format!("rendering blocked editing: {reason}")),
            None => Ok(()),
        }
    }

    /// The tools' `paused` for an edit, or for opening or applying a text
    /// draft: whether the session cannot prepare an edit. While rendering
    /// pauses editing each is refused here, in the pause's own words; then
    /// as [`Self::edit_paused`] refuses it.
    /// Nothing is changed, so an open draft keeps its text.
    fn edit_unavailable(&self) -> Result<bool> {
        self.refuse_while_paused()?;
        self.refuse_view_only()?;
        self.edit_paused()
    }

    /// Whether the session cannot edit now, for the tools' `paused`. When
    /// the session cannot prepare an edit (it is blocked, say), the edit is
    /// refused here in that reason's words
    /// ([`tilewright_editor_ui::Session::prepare_refusal`]), and in a
    /// view-only window in the session's view-only words. Nothing is
    /// changed.
    fn edit_paused(&self) -> Result<bool> {
        match self.session.prepare_refusal() {
            // A view-only window refuses in the session's own words.
            None if !self.session.catalog().editable() => {
                Err(tilewright_editor_ui::VIEW_ONLY.into())
            }
            None => Ok(false),
            Some(refusal) => Err(refusal.reason().into()),
        }
    }

    /// The refusal of an edit while the view window lies outside the
    /// catalog's edit area, in the session's words.
    fn refuse_view_only(&self) -> Result<()> {
        if self.session.can_prepare() && !self.session.catalog().editable() {
            return Err(tilewright_editor_ui::VIEW_ONLY.into());
        }
        Ok(())
    }

    fn action(&mut self, action: Action) -> Result<()> {
        let advice = undrawable_advice(Some(&action));
        self.advised_action(action, advice)
    }

    /// [`Self::action`] with `advice` for a change that cannot be drawn at
    /// this view, in place of its kind's. Every edit, Undo and Redo is
    /// published in the dispatch, after its World is drawn at this view:
    /// a change that cannot be drawn is refused before anything is saved.
    fn advised_action(&mut self, action: Action, advice: &str) -> Result<()> {
        self.refuse_while_paused()?;
        // An edit that would write to a hidden layer is refused before
        // anything is prepared (ADR 0021, E3).
        self.refuse_hidden(&action)?;
        // An area erase records the layers it skips.
        let action = self.skipping_hidden(action);
        let undo = matches!(action, Action::Undo);
        let depths = self.session.history().depths();
        let placing = self.place_key();
        // What the hidden layers hold, to say when an Undo or Redo changed
        // them; empty while none is hidden.
        let history = matches!(action, Action::Undo | Action::Redo);
        let hidden_before = history.then(|| self.hidden_content());
        let mut undrawable = None;
        // The change must be drawable with every layer shown, whatever the
        // window hides: hiding never lets an undrawable change be saved.
        let shown = ViewSpec {
            hidden_layers: std::collections::BTreeSet::new(),
            ..self.view.clone()
        };
        let result = self.funnel(|app| {
            let view = &shown;
            let refused = &mut undrawable;
            let root = app.session.history().document().source().try_clone();
            app.session
                .dispatch_checked(action, &mut app.recovery, |prepared| {
                    loader::prepare_view(
                        &root,
                        prepared.change.world(),
                        prepared.catalog,
                        prepared.resources,
                        view,
                        PreviewLimits::default(),
                    )
                    .map(drop)
                    .map_err(|error| {
                        *refused = Some(error.to_string());
                        tilewright_editor_ui::SessionError::new(
                            tilewright_editor_ui::RefusalCode::TargetUnsupported,
                            UNDRAWABLE_CHANGE,
                        )
                    })
                })
                .map_err(|error| error.to_string())
        });
        // A change whose World cannot be drawn at the current view (heights
        // too steep for the ground art at this zoom) was refused before it
        // was published, rather than published with editing paused.
        if let Some(reason) = undrawable {
            let notice = undrawable_notice(advice, &reason);
            self.notice = Some(notice.clone());
            return Err(notice);
        }
        // What the status line says reverses the last saved change.
        if self.session.history().depths() != depths {
            self.undone = undo;
            self.keep_saved_words(placing);
            self.layers.changed =
                hidden_before.is_some_and(|before| before != self.hidden_content());
        }
        result
    }

    /// The one path every edit, selection and history action takes:
    /// `dispatch`, then the recovery descriptor, a rebuild from the
    /// session's actual World and the report.
    fn funnel(&mut self, dispatch: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        let before = self.session.history().document().revision();
        let depths = self.session.history().depths();
        let result = dispatch(self);
        if let Some(error) = self.recovery.last_error() {
            self.session.set_recovery_descriptor(error.to_string());
        } else if let Some(record) = self.recovery.records().last() {
            self.session.set_recovery_descriptor(format!(
                "{} sha256={}",
                record.name,
                tilewright_editor_document::revision_hex(&record.sha256)
            ));
        }
        // Always rebuild from Session's actual current World.
        let refreshed = self.rebuild();
        // The remembered road follows what this dispatch did to History.
        let (plane, layer, bounds) = self.session.catalog().view();
        self.roads.settle(tilewright_editor_ui::road::Settled {
            before,
            after: self.session.history().document().revision(),
            view: (plane, layer, bounds),
        });
        // Notes are printed once, by the dispatch that saved their change.
        self.report(self.session.history().depths() != depths);
        match result {
            Err(original) => Err(original),
            Ok(()) => refreshed,
        }
    }

    /// Prints the diagnostics and the session state, and, when this
    /// dispatch saved a change (`saved`), its notes.
    fn report(&self, saved: bool) {
        for diagnostic in &self.prepared.diagnostics {
            println!(
                "diagnostic {}: {}",
                terminal_field(diagnostic.code),
                terminal_field(&diagnostic.message)
            );
        }
        println!(
            "state={} selection={:?} history={:?}",
            terminal_field(&self.session.status().to_string()),
            self.session.selection(),
            self.session.history().depths()
        );
        for note in self.session.notes().iter().filter(|_| saved) {
            println!("note {}", terminal_field(note));
        }
        // Only a blocked session keeps the change it tried to publish.
        if let Some(pending) = self.session.history().pending() {
            let mut remaining = 128 << 10;
            for file in pending.changed() {
                let text = format!(
                    "--- {}\n{}\n+++ {}\n{}\n",
                    file.path,
                    file.before.as_deref().unwrap_or("<absent>"),
                    file.path,
                    file.after.as_deref().unwrap_or("<absent>")
                );
                if text.len() > remaining {
                    println!("diff display truncated; plan retained");
                    break;
                }
                print!("{}", terminal_safe(&text));
                remaining -= text.len();
            }
        }
    }

    fn click(&mut self, x: u32, y: u32) -> Result<()> {
        self.refuse_while_paused()?;
        loader::revalidate(
            self.session.history().document().source(),
            self.session.catalog(),
            self.session.resources(),
            PreviewLimits::default(),
        )
        .map_err(|error| error.to_string())?;
        if matches!(self.tools.mode(), ToolMode::Select | ToolMode::Move) {
            return self.click_stack(x, y);
        }
        self.forget_stack();
        let key = self
            .prepared
            .pick(
                self.view.frame_revision,
                x,
                y,
                matches!(
                    self.tools.mode(),
                    ToolMode::Terrain | ToolMode::Zone | ToolMode::Anchor | ToolMode::Sculpt
                ),
            )
            .map_err(|error| error.to_string())?
            .ok_or("no selectable semantic hit at this pixel")?;
        self.action(Action::Select {
            generation: self.view.frame_revision,
            key,
        })
    }

    fn nudge(&mut self, delta: [i64; 2]) -> Result<()> {
        // As for a pan, the step is the one the view shows: turned back to
        // the plane in a turned view (ADR 0022).
        let mut delta = delta;
        for _ in 0..self.view.rotation % 4 {
            delta = [delta[1], -delta[0]];
        }
        self.refuse_while_paused()?;
        self.refuse_view_only()?;
        if self.edit_paused()? {
            return Err(tilewright_editor_ui::tools::EDITING_PAUSED.into());
        }
        let Some(SelectionKey::Object { uid }) = self.session.selection().cloned() else {
            return Err("select an editable object first".into());
        };
        let location = self
            .session
            .world()
            .object_location(&uid)
            .ok_or("selection no longer exists")?;
        let at = self
            .session
            .world()
            .object(&uid)
            .and_then(|object| object.at)
            .ok_or("selection is not placed")?;
        let x = location
            .chunk
            .1
            .checked_mul(32)
            .and_then(|value| value.checked_add(i64::from(at[0])))
            .and_then(|value| value.checked_add(delta[0]))
            .ok_or("coordinate overflow")?;
        let y = location
            .chunk
            .2
            .checked_mul(32)
            .and_then(|value| value.checked_add(i64::from(at[1])))
            .and_then(|value| value.checked_add(delta[1]))
            .ok_or("coordinate overflow")?;
        self.action(Action::Move {
            uid,
            x,
            y,
            expected: self.session.history().document().revision(),
        })
    }

    fn field(&mut self) -> Result<()> {
        let Some(SelectionKey::Object { uid }) = self.session.selection().cloned() else {
            return Err("select an object with a field capability first".into());
        };
        let field = self
            .session
            .catalog()
            .editable_fields(self.session.world(), &uid)
            .first()
            .map(|field| (*field).to_owned())
            .ok_or("selected object has no field capability")?;
        self.control(Control::Field(field))?;
        while self.tools.draft_text().is_some_and(|text| !text.is_empty()) {
            self.tools.backspace();
        }
        self.tools
            .input("Edited offline")
            .map_err(|error| error.to_string())?;
        self.control(Control::ApplyDraft)
    }

    fn paint(&mut self) -> Result<()> {
        let key = self
            .session
            .selection()
            .ok_or("select a cell in terrain mode first")?;
        let inspected = inspector::inspect(
            self.session.world(),
            self.session.catalog(),
            self.session.selection(),
            self.session.generation(),
            self.session.history().document().revision(),
        );
        let action = self
            .tools
            .paint_action(
                &inspected,
                key,
                self.blocked.is_some() || self.edit_paused()?,
            )
            .map_err(|error| error.to_string())?;
        self.action(action)
    }

    /// Delete the selected object through one `object.remove`.
    fn delete_selected(&mut self) -> Result<()> {
        if self.tools.stroking() {
            return Err("finish the brush stroke before deleting".into());
        }
        let inspected = inspector::inspect(
            self.session.world(),
            self.session.catalog(),
            self.session.selection(),
            self.session.generation(),
            self.session.history().document().revision(),
        );
        let unavailable = self.edit_unavailable()?;
        let action = self
            .tools
            .remove_action(&inspected, unavailable)
            .map_err(|error| error.to_string())?;
        self.action(action)
    }

    /// Place mode: the tile under physical world pixel `x, y` in the exact
    /// cell mask (empty tiles included) receives one new object of the
    /// chosen prototype, through one `object.insert`.
    fn place_at(&mut self, x: u32, y: u32) -> Result<()> {
        self.refuse_while_paused()?;
        loader::revalidate(
            self.session.history().document().source(),
            self.session.catalog(),
            self.session.resources(),
            PreviewLimits::default(),
        )
        .map_err(|error| error.to_string())?;
        let cell = self
            .prepared
            .pick(self.view.frame_revision, x, y, true)
            .map_err(|error| error.to_string())?
            .ok_or("no tile under the pointer")?;
        let action = self
            .tools
            .place_action(
                self.session.catalog(),
                &cell,
                self.session.history().document().revision(),
                self.blocked.is_some() || self.edit_paused()?,
            )
            .map_err(|error| error.to_string())?;
        self.action(action)
    }

    /// Enter Place mode, choosing the first palette prototype when none is
    /// chosen yet. Refused, with a plain reason, when nothing is placeable.
    fn enter_place_mode(&mut self) -> Result<()> {
        let palette = tools::object_palette(self.session.catalog());
        let Some(first) = palette.first().map(|proto| (*proto).to_owned()) else {
            return Err(NOTHING_TO_PLACE.into());
        };
        self.tools.set_mode(ToolMode::Place);
        if self.tools.placement_choice().is_none() {
            self.tools
                .choose_placement(self.session.catalog(), &first)
                .map_err(|error| error.to_string())?;
        }
        self.sidebar_scroll = 0;
        Ok(())
    }

    /// Enter Sculpt mode, which shows the height tint. Refused, with a
    /// plain reason, when the catalog does not grant `editing.heights`.
    fn enter_sculpt_mode(&mut self) -> Result<()> {
        if self.session.catalog().editing().heights.is_none() {
            return Err(NOTHING_TO_SCULPT.into());
        }
        self.tools.set_mode(ToolMode::Sculpt);
        self.sidebar_scroll = 0;
        Ok(())
    }

    /// Whether the current selection is an object the catalog lets the
    /// author delete.
    fn selection_deletable(&self) -> bool {
        matches!(
            inspector::inspect(
                self.session.world(),
                self.session.catalog(),
                self.session.selection(),
                self.session.generation(),
                self.session.history().document().revision(),
            )
            .selection,
            Some(SelectionSummary::Object {
                deletable: true,
                ..
            })
        )
    }

    /// Press: select the cell under the pointer through the ordinary exact
    /// mask, then begin a stroke there and keep that frame's cell mask for
    /// the drag samples. Nothing is prepared until release.
    fn begin_stroke(&mut self, x: u32, y: u32) -> Result<()> {
        // In Zone mode without the paint grant or a chosen zone a press only
        // selects the tile, so its zone can be inspected.
        if self.tools.mode() == ToolMode::Zone
            && (!self.session.catalog().editing().zones.paint || self.tools.zone_choice().is_none())
        {
            return self.click(x, y);
        }
        self.click(x, y)?;
        let paused = self.blocked.is_some() || self.edit_paused()?;
        // A scatter stroke gets a fresh seed at its press, from the
        // session's random source; the stroke and its action record it, so
        // the preview, the release and a replay all draw the same values.
        let seed = if self.tools.mode() == ToolMode::Terrain
            && self.tools.scatter_choice().is_some()
            && !self.tools.filling()
            && !paused
        {
            self.session
                .draw_seed()
                .map_err(|error| error.to_string())?
        } else {
            0
        };
        let key = self
            .session
            .selection()
            .ok_or("select a cell in terrain mode first")?;
        let inspected = inspector::inspect(
            self.session.world(),
            self.session.catalog(),
            self.session.selection(),
            self.session.generation(),
            self.session.history().document().revision(),
        );
        // A flatten stroke samples its target once, here at the press,
        // from the committed World under the pressed tile; the stroke and
        // its action keep it however the drag goes on.
        if self.tools.mode() == ToolMode::Sculpt
            && self.tools.sculpt_tool() == SculptTool::Flatten
            && !paused
        {
            let SelectionKey::Cell {
                plane, layer, x, y, ..
            } = key
            else {
                return Err("select a cell in sculpt mode first".into());
            };
            let target = tilewright_editor_ui::sculpt::flatten_target(
                self.session.history().document().world(),
                self.session.catalog(),
                plane,
                *layer,
                [*x, *y],
            )?;
            self.tools
                .begin_flatten_stroke(&inspected, key, paused, target)
                .map_err(|error| error.to_string())?;
        } else if self.tools.mode() == ToolMode::Sculpt
            && self.tools.sculpt_tool().line()
            && !paused
        {
            // A ramp samples its start height, and a cliff its top, once,
            // here at the press, from the committed World under the
            // pressed tile; a ramp samples its end at the release.
            let SelectionKey::Cell {
                plane, layer, x, y, ..
            } = key
            else {
                return Err("select a cell in sculpt mode first".into());
            };
            let what = if self.tools.sculpt_tool() == SculptTool::Ramp {
                line_stroke::Sample::RampStart
            } else {
                line_stroke::Sample::CliffTop
            };
            let height = line_stroke::sample(
                self.session.history().document().world(),
                self.session.catalog(),
                plane,
                *layer,
                [*x, *y],
                what,
            )?;
            self.tools
                .begin_line_stroke(&inspected, key, paused, height)
                .map_err(|error| error.to_string())?;
        } else {
            self.tools
                .begin_seeded_stroke(&inspected, key, paused, seed)
                .map_err(|error| error.to_string())?;
        }
        match self.prepared.mask(self.view.frame_revision, true) {
            Ok(mask) => {
                self.stroke_mask = Some(mask);
                Ok(())
            }
            Err(error) => {
                self.tools.cancel_stroke();
                Err(error.to_string())
            }
        }
    }

    /// One drag sample at a physical world pixel. Samples off the map add
    /// nothing; the next hit joins the line from the last covered cell.
    fn stroke_sample(&mut self, x: u32, y: u32) -> Result<()> {
        if !self.tools.stroking() {
            return Ok(());
        }
        let Some(mask) = &self.stroke_mask else {
            self.interrupt_stroke();
            return Err(STROKE_INTERRUPTED.into());
        };
        // Reflow keeps the generation, so also require the mask's own size;
        // reflow and rebuild end the stroke before either can change.
        let viewport = self.prepared.cell_scene.viewport();
        if mask.generation() != self.view.frame_revision
            || mask.size() != [viewport.width, viewport.height]
        {
            self.interrupt_stroke();
            return Err(STROKE_INTERRUPTED.into());
        }
        let Some(cell) = mask.pick(x, y).map_err(|error| error.to_string())? else {
            return Ok(());
        };
        self.tools
            .extend_stroke(&cell, self.view.frame_revision)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    /// Release: the whole gesture becomes one published transaction.
    fn finish_stroke(&mut self) -> Result<()> {
        self.stroke_mask = None;
        // While rendering pauses editing the gesture prepares nothing, in
        // the pause's own words; a stroke from an earlier view still says
        // so first. Either way the stroke ends, as a refused release does.
        if self.tools.stroke_generation() == Some(self.view.frame_revision)
            && let Err(reason) = self.refuse_while_paused()
        {
            self.tools.cancel_stroke();
            return Err(reason);
        }
        // A session that cannot prepare for another reason (blocked, say)
        // refuses in that reason's words, and the stroke ends too.
        let paused = match self.edit_paused() {
            Ok(paused) => self.blocked.is_some() || paused,
            Err(reason) => {
                self.tools.cancel_stroke();
                return Err(reason);
            }
        };
        let action = if self.tools.line_stroke().is_some() {
            self.tools.finish_line_stroke(
                self.session.history().document().world(),
                self.session.catalog(),
                self.view.frame_revision,
                paused,
            )?
        } else {
            self.tools
                .finish_stroke(self.view.frame_revision, paused)
                .map_err(|error| error.to_string())?
        };
        match action {
            Some(action) => self.action(action),
            None => Ok(()),
        }
    }

    /// Abandon a running stroke without preparing anything.
    fn interrupt_stroke(&mut self) {
        self.stroke_mask = None;
        if self.tools.cancel_stroke() {
            self.notice = Some(STROKE_INTERRUPTED.into());
        }
    }

    /// The fill or replace a click on the hovered cell would prepare, or why
    /// there is none; `None` without a hovered cell of the current frame or
    /// outside Terrain mode's Fill and Replace rules.
    fn hovered_fill(&self) -> Option<std::result::Result<Action, String>> {
        let (frame, cell) = self.hover.cell.as_ref()?;
        if *frame != self.view.frame_revision || !self.tools.filling() {
            return None;
        }
        Some(
            self.tools
                .fill_action(
                    self.committed_world(),
                    self.session.catalog(),
                    cell,
                    self.session.history().document().revision(),
                    self.blocked.is_some() || !self.session.can_edit(),
                )
                .map_err(|error| error.to_string()),
        )
    }

    /// Bring [`Application::fill_preview`] up to date: recomputed only when
    /// what decides it changed.
    fn refresh_fill_preview(&mut self) {
        let Some(Ok(action)) = self.hovered_fill() else {
            self.hover.preview = None;
            return;
        };
        let (frame, generation) = (self.view.frame_revision, self.session.generation());
        if self.hover.preview.as_ref().is_some_and(|preview| {
            preview.frame == frame && preview.generation == generation && preview.action == action
        }) {
            return;
        }
        let changes = self
            .session
            .fill_changes(&action)
            .map_err(|error| error.to_string());
        self.hover.preview = Some(FillPreview {
            frame,
            generation,
            action,
            changes,
        });
    }

    /// The cells the fill preview marks: only a preview of the current
    /// frame and session, for a hovered fill that is still the one shown.
    fn fill_changes(&self) -> Option<&[[i64; 2]]> {
        let preview = self.hover.preview.as_ref()?;
        let current = preview.frame == self.view.frame_revision
            && self.prepared.frame_revision == self.view.frame_revision
            && preview.generation == self.session.generation()
            && matches!(self.hovered_fill(), Some(Ok(action)) if action == preview.action);
        current.then_some(())?;
        preview.changes.as_deref().ok()
    }

    /// Hover in Terrain mode's Fill and Replace rules: the cell under
    /// physical pixel `(x, y)`, picked from the frame's one hover mask, or
    /// none off the map. Nothing is computed while the session cannot
    /// prepare a change (paused or blocked), and nothing more
    /// than the pick while the pointer stays in the same cell.
    fn hover_at(&mut self, pixel: Option<(u32, u32)>) {
        self.hover.pixel = pixel;
        let hovering = self.tools.filling() || self.stamping() || self.placing();
        if self.blocked.is_some() || !self.session.can_edit() || !hovering {
            self.hover.cell = None;
            self.hover.preview = None;
            if !hovering {
                self.hover.mask = None;
            }
            return;
        }
        let cell = pixel.and_then(|(x, y)| match self.hover_mask_pick(x, y) {
            Some(key @ SelectionKey::Cell { .. }) => Some(key),
            _ => None,
        });
        let hover = cell.map(|cell| (self.view.frame_revision, cell));
        if hover == self.hover.cell {
            return;
        }
        if hover.is_none() {
            self.keep_saved_words(None);
        }
        self.hover.cell = hover;
        self.refresh_fill_preview();
    }

    /// Whether Place mode puts a stamp down: the hovered cell then shows
    /// where its objects would go.
    /// Not while a portal pick step is open: the click then picks the
    /// portal's target, so no stamp may be previewed or promised.
    /// Nor while Copy area is armed or dragged: the press then starts a
    /// rectangle.
    fn stamping(&self) -> bool {
        self.tools.mode() == ToolMode::Place
            && self.tools.stamp_chosen()
            && !self.tools.portal_picking()
            && self.tools.capture_gesture().is_none()
    }

    /// What the status line calls the chosen stamp: its
    /// catalog name, or "the copy" for a copy captured from the map.
    fn stamp_name(&self) -> Option<&str> {
        if self.tools.copy_choice().is_some() {
            return Some("the copy");
        }
        self.tools.stamp_choice()
    }

    /// The active view's projection, which decides M's rule (a left-right
    /// flip on screen) and how the Turn and Mirror buttons read the state.
    fn stamp_view(&self) -> tilewright_editor_ui::stamps::StampView {
        tilewright_editor_ui::stamps::StampView::of(&self.session.world().profile().projection)
            .turned(self.view.rotation)
    }

    /// How many objects the chosen stamp or copy puts down.
    fn stamp_count(&self) -> usize {
        if let Some(copy) = self.tools.copy_choice() {
            return copy.objects().len();
        }
        self.tools
            .stamp_choice()
            .and_then(|name| self.session.catalog().editing().stamps.get(name))
            .map_or(0, |stamp| stamp.objects.len())
    }

    /// Where the chosen stamp's objects would go if the hovered cell were
    /// clicked: the action a click would prepare there, with each object's
    /// tile. `None` without a hovered cell of the current frame, outside
    /// Place mode with a stamp, or while nothing can be prepared.
    fn stamp_preview(&self) -> Option<StampPreview> {
        let (frame, cell) = self.hover.cell.as_ref()?;
        if *frame != self.view.frame_revision
            || self.prepared.frame_revision != self.view.frame_revision
            || !self.stamping()
            || self.blocked.is_some()
            || !self.session.can_edit()
        {
            return None;
        }
        let action = self
            .tools
            .place_action(
                self.session.catalog(),
                cell,
                self.session.history().document().revision(),
                false,
            )
            .ok()?;
        let Action::PlaceObjects {
            plane,
            layer,
            x,
            y,
            objects,
            ..
        } = &action
        else {
            return None;
        };
        let catalog = self.session.catalog();
        let tiles: Vec<Option<[i64; 2]>> = objects
            .iter()
            .map(|object| tilewright_editor_ui::stamp::member_tile([*x, *y], object.offset))
            .collect();
        let outside = tiles
            .iter()
            .filter(|tile| {
                tile.is_none_or(|[tx, ty]| !catalog.tile_in_active_view(plane, *layer, tx, ty))
            })
            .count();
        let SelectionKey::Cell { grid, .. } = cell else {
            return None;
        };
        Some(StampPreview {
            grid: grid.clone(),
            tiles: tiles.into_iter().flatten().collect(),
            outside,
            action,
        })
    }

    /// The status line while hovering with a stamp: where it would go and
    /// how many of its objects fall outside the view (the click is then
    /// refused by the engine, in its own words).
    fn stamp_status(&self) -> Option<String> {
        let preview = self.stamp_preview()?;
        let Action::PlaceObjects { x, y, objects, .. } = &preview.action else {
            return None;
        };
        let name = self.stamp_name()?;
        let count = objects_words(objects.len());
        Some(if preview.outside == 0 {
            format!(
                "Stamp {name} at ({x}, {y}): {count}; click to place.{}",
                if self.preview_omitted {
                    " Too many cells to preview."
                } else if self.prepared.cell_slots().is_none() {
                    " Preview unavailable for this view."
                } else {
                    ""
                }
            )
        } else {
            format!(
                "Stamp {name} at ({x}, {y}): {} of {count} outside the view.",
                preview.outside
            )
        })
    }

    /// Forget where the pointer is: after a mode or rule change, or when it
    /// leaves the window, no preview shows until it moves over the map
    /// again, so a preview never names a cell the pointer is not on.
    fn forget_hover(&mut self) {
        self.hover.cell = None;
        self.hover.pixel = None;
        self.hover.preview = None;
        self.hover.mask = None;
    }

    /// Pick the hovered cell again when the frame changed under a pointer
    /// that has not moved: at most one mask for the new frame.
    fn rehover(&mut self) {
        let stale = self
            .hover
            .cell
            .as_ref()
            .is_none_or(|(frame, _)| *frame != self.view.frame_revision);
        if stale && let Some(pixel) = self.hover.pixel {
            self.hover_at(Some(pixel));
        }
    }

    /// The key under physical pixel `(x, y)` in the current frame's exact
    /// cell mask, built at most once per frame.
    fn hover_mask_pick(&mut self, x: u32, y: u32) -> Option<SelectionKey> {
        let viewport = self.prepared.cell_scene.viewport();
        let current = self.hover.mask.as_ref().is_some_and(|mask| {
            mask.generation() == self.view.frame_revision
                && mask.size() == [viewport.width, viewport.height]
        });
        if !current {
            self.hover.mask = self.prepared.mask(self.view.frame_revision, true).ok();
            self.hover.masks += 1;
        }
        self.hover.mask.as_ref()?.pick(x, y).ok().flatten()
    }

    /// A click with the Fill or Replace rule: select the cell through the
    /// ordinary exact mask, as a brush press does, then prepare the fill or
    /// replace from it as one change, published at once.
    fn fill_at(&mut self, x: u32, y: u32) -> Result<()> {
        self.click(x, y)?;
        let cell = self
            .session
            .selection()
            .cloned()
            .ok_or("select a cell in terrain mode first")?;
        let action = self
            .tools
            .fill_action(
                self.committed_world(),
                self.session.catalog(),
                &cell,
                self.session.history().document().revision(),
                self.blocked.is_some() || self.edit_paused()?,
            )
            .map_err(|error| error.to_string())?;
        self.action(action)
    }

    /// A click with the Road rule: the tile under the pointer in the exact
    /// cell mask becomes the road's next point (the first one begins it).
    /// Nothing is selected or prepared. A click that hits no tile adds
    /// nothing and says so; it never picks a nearby tile. A road that
    /// scatters gets its seed from the session's random source here, once.
    fn road_click(&mut self, x: u32, y: u32) -> Result<()> {
        self.refuse_while_paused()?;
        loader::revalidate(
            self.session.history().document().source(),
            self.session.catalog(),
            self.session.resources(),
            PreviewLimits::default(),
        )
        .map_err(|error| error.to_string())?;
        let cell = self
            .prepared
            .pick(self.view.frame_revision, x, y, true)
            .map_err(|error| error.to_string())?
            .ok_or(ROAD_OFF_VIEW)?;
        // A road begun on the end of the styled road just built continues
        // it ([`StyledEnd`]).
        let end = self
            .roads
            .styled_end(
                self.session.history().document().revision(),
                self.session.catalog().view(),
            )
            .cloned();
        self.tools.add_road_point(
            self.session.history().document().world(),
            self.session.catalog(),
            &cell,
            self.edit_paused()?,
            end.as_ref(),
        )?;
        self.seed_road()?;
        self.notice = None;
        self.view_note = None;
        self.presented_generation = None;
        Ok(())
    }

    /// Draw the road's scatter seed when it scatters and has none yet.
    fn seed_road(&mut self) -> Result<()> {
        if self.tools.road_needs_seed(self.session.catalog()) {
            let seed = self
                .session
                .draw_seed()
                .map_err(|error| error.to_string())?;
            self.tools.seed_road(seed);
        }
        Ok(())
    }

    /// Enter with a road: its one paint or scatter action, dispatched and
    /// published as every edit is. Only a published change ends the
    /// road; a refusal (nothing to change, a pause, one point) keeps it, so
    /// the person can extend it, shorten it or drop it.
    fn finish_road(&mut self) -> Result<()> {
        self.refuse_while_paused()?;
        let action = self.tools.road_action(
            self.committed_world(),
            self.session.catalog(),
            self.session.history().document().revision(),
            self.view.frame_revision,
            self.edit_paused()?,
        )?;
        // The road's cells are remembered for Grade road once this change
        // is published ([`RoadMemory`]); a styled road's end, for a carve
        // that continues it.
        if let Some(built) = self
            .tools
            .road()
            .and_then(|road| BuiltRoad::of(road, &action))
        {
            self.roads.stage(built);
        } else if let Some(end) = StyledEnd::of(&action) {
            self.roads.stage_styled(end);
        }
        let result = self.action(action);
        self.roads.unstage();
        result?;
        self.tools.drop_road();
        Ok(())
    }

    /// The remembered road Grade road acts on: the last road built, at
    /// the committed revision and active view its change (or a grade of
    /// it) left.
    fn graded_road(&self) -> Option<&BuiltRoad> {
        self.roads.road(
            self.session.history().document().revision(),
            self.session.catalog().view(),
        )
    }

    /// Why Grade road is unavailable now, as its sidebar row says it and as
    /// a control or key is refused; `None` when it can prepare. A road
    /// being drawn is the road fence's ([`road_allows`]).
    fn grade_unavailable(&self) -> Option<(&'static str, String)> {
        if self.session.catalog().editing().heights.is_none() {
            return Some((
                "Grading needs editing.heights",
                tilewright_editor_ui::road::GRADE_UNGRANTED.into(),
            ));
        }
        if self.graded_road().is_none() {
            return Some((GRADE_NO_ROAD_ROW, GRADE_NO_ROAD.into()));
        }
        if let Err(reason) = self.refuse_while_paused() {
            return Some(("Grading: editing is paused", reason));
        }
        match self.session.prepare_refusal() {
            None => {}
            Some(refusal) => {
                return Some(("Grading: editing unavailable", refusal.reason().into()));
            }
        }
        if !self.session.can_edit() {
            return Some((
                "Grading: editing unavailable",
                self.session.status().message.clone(),
            ));
        }
        None
    }

    /// Grade road: the existing height edit `grade` over the remembered
    /// road's cells, dispatched and published as every edit is. The
    /// flatten target is read now from the committed World at the road's
    /// first point. Publishing it keeps the road remembered (its cells are
    /// still the road's); a refusal does too.
    fn grade_road(&mut self, grade: RoadGrade) -> Result<()> {
        if let Some((_, reason)) = self.grade_unavailable() {
            return Err(reason);
        }
        let road = self.graded_road().cloned().ok_or(GRADE_NO_ROAD)?;
        let action = road.grade(
            grade,
            self.session.history().document().world(),
            self.session.catalog(),
            self.session.history().document().revision(),
            self.tools
                .walkable_in(self.session.history().document().world()),
        )?;
        self.roads.stage(road);
        let result = self.advised_action(action, grade_advice(grade));
        self.roads.unstage();
        result
    }

    /// What finishing the road would prepare now, or `None` without one.
    fn road_preview(&self) -> Option<RoadPreview> {
        let road = self.tools.road()?;
        if let Some(styled) = self.styled_preview() {
            return Some(RoadPreview {
                points: road.points().to_vec(),
                stroke: Err("a road style draws this road".into()),
                changes: styled
                    .plan
                    .clone()
                    .map(|plan| plan.map(|plan| plan.ground).unwrap_or_default()),
                styled: Some(styled),
            });
        }
        let stroke = self
            .tools
            .road_stroke(
                self.committed_world(),
                self.session.catalog(),
                self.session.history().document().revision(),
                self.view.frame_revision,
            )?
            .map_err(|error| error.to_string());
        let changes = match &stroke {
            Ok(stroke) => self
                .session
                .stroke_changes(stroke)
                .map_err(|error| error.message().to_owned()),
            Err(reason) => Err(reason.clone()),
        };
        Some(RoadPreview {
            points: road.points().to_vec(),
            stroke,
            changes,
            styled: None,
        })
    }

    /// The status line while a road is drawn.
    fn road_status(&self) -> Option<String> {
        // On a hidden grid the status line says the edit would be refused.
        if self.terrain_hidden_status().is_some() {
            return None;
        }
        // A session that cannot edit keeps its own status line.
        if !self.session.can_edit() {
            return None;
        }
        let preview = self.road_preview()?;
        let count = preview.points.len();
        let points = if count == 1 {
            "1 point".to_owned()
        } else {
            format!("{count} points")
        };
        if let Some(styled) = &preview.styled {
            return Some(self.styled_status(styled, &points));
        }
        let head = match &preview.stroke {
            Ok(stroke) => format!(
                "Road {}{}: {points}, {} {}",
                road_target_words(self.session.world(), stroke.grid(), stroke.target()),
                by_terrain_words(stroke.by_terrain()),
                stroke.len(),
                if stroke.len() == 1 { "cell" } else { "cells" }
            ),
            Err(_) => format!("Road: {points}"),
        };
        let keys = if count < 2 {
            "click the next point, Backspace removes it, Esc drops it."
        } else {
            "Enter builds it, Backspace removes a point, Esc drops it."
        };
        Some(match &preview.changes {
            Ok(cells) => format!(
                "{head}, {} to change; {keys}{}{}",
                cells.len(),
                if preview
                    .stroke
                    .as_ref()
                    .is_ok_and(tilewright_editor_ui::brush::Stroke::capped)
                {
                    " Brush limit reached."
                } else {
                    ""
                },
                if self.preview_omitted {
                    " Too many cells to preview."
                } else if self.prepared.cell_slots().is_none() {
                    " Preview unavailable for this view."
                } else {
                    ""
                }
            ),
            Err(reason) => format!("{head}; Enter prepares nothing: {reason}"),
        })
    }

    /// The frame evidence's `road` member while a road is drawn: its
    /// points, the brush, what it covers and changes, or the refusal.
    fn road_frame(&self) -> Option<serde_json::Value> {
        let preview = self.road_preview()?;
        if let Some(styled) = &preview.styled {
            let mut record = serde_json::json!({"points": preview.points});
            self.styled_frame(styled, &mut record);
            return Some(record);
        }
        let brush = self.tools.brush();
        let mut record = serde_json::json!({
            "points": preview.points,
            "brush": {"shape": brush.shape.as_str(), "width": brush.diameter()},
        });
        if let Ok(stroke) = &preview.stroke {
            match stroke.target() {
                StrokeTarget::Scatter { palette, seed } => {
                    record["palette"] = terminal_field(palette).into();
                    record["seed"] = (*seed).into();
                }
                StrokeTarget::Terrain(proto) => {
                    record["proto"] = proto.as_deref().map(terminal_field).into();
                    if stroke.by_terrain() {
                        record["by_terrain"] = true.into();
                    }
                }
                _ => {}
            }
            record["cells"] = stroke.len().into();
            if stroke.capped() {
                record["capped"] = true.into();
            }
        }
        match self.refuse_while_paused().and(preview.changes) {
            Ok(cells) => {
                record["changes"] = cells.len().into();
                record["first"] = cells.iter().take(8).copied().collect::<Vec<_>>().into();
            }
            Err(reason) => record["refused"] = terminal_field(&reason).into(),
        }
        Some(record)
    }

    /// [`Session::stroke_changes`] for `stroke`, from a cache for height
    /// strokes: a live preview asks for the same plan several times a
    /// frame (marks, status, details, evidence), and keeping it walkable
    /// plans it twice. Kept for the last two strokes asked for (with and
    /// without walkable) while the session generation, the committed
    /// revision, the view and the range stay the same.
    fn stroke_plan(
        &self,
        stroke: &tilewright_editor_ui::brush::Stroke,
    ) -> std::result::Result<Vec<[i64; 2]>, tilewright_editor_ui::SessionError> {
        if !matches!(
            stroke.target(),
            StrokeTarget::Heights { .. }
                | StrokeTarget::Flatten { .. }
                | StrokeTarget::Smooth { .. }
        ) {
            return self.session.stroke_changes(stroke);
        }
        let generation = self.session.generation();
        let revision = self.session.history().document().revision();
        let (plane, layer, bounds) = self.session.catalog().view();
        let heights = self.session.catalog().editing().heights;
        let same = |plan: &StrokePlan| {
            plan.generation == generation
                && plan.revision == revision
                && plan.view.0 == plane
                && plan.view.1 == layer
                && plan.view.2 == bounds
                && plan.heights == heights
                && plan.plane == stroke.plane()
                && plan.layer == stroke.layer()
                && &plan.target == stroke.target()
                && plan.walkable == stroke.walkable()
                && plan.cells.len() == stroke.len()
                && plan.cells.iter().copied().eq(stroke.cells())
        };
        if let Some(plan) = self.stroke_plans.borrow().iter().find(|plan| same(plan)) {
            return plan.changes.clone();
        }
        let changes = self.session.stroke_changes(stroke);
        let mut cached = self.stroke_plans.borrow_mut();
        if cached.len() >= 2 {
            cached.remove(0);
        }
        cached.push(StrokePlan {
            generation,
            revision,
            view: (plane.to_owned(), layer, bounds),
            heights,
            plane: stroke.plane().to_owned(),
            layer: stroke.layer(),
            target: stroke.target().clone(),
            walkable: stroke.walkable(),
            cells: stroke.cells().collect(),
            changes: changes.clone(),
        });
        changes
    }

    /// What the running stroke's release would do, when it is a sculpt
    /// stroke of the current frame: the cells the engine's plan changes (the
    /// preview marks exactly these) and those it leaves out, or its refusal.
    fn sculpt_preview(&self) -> Option<SculptPreview> {
        let stroke = self.tools.stroke()?;
        let goal = match *stroke.target() {
            StrokeTarget::Heights { amount } => SculptGoal::Amount(amount),
            StrokeTarget::Flatten { target } => SculptGoal::Target(target),
            StrokeTarget::Smooth { kernel } => SculptGoal::Kernel(kernel),
            _ => return None,
        };
        // Kept walkable, the cells the tool's own rule would change too, so
        // that those the clamp holds are counted as held, not at the end.
        let unclamped = stroke.walkable().then(|| {
            let mut plain = stroke.clone();
            plain.set_walkable(false);
            self.stroke_plan(&plain).map_or(0, |cells| cells.len())
        });
        let plan = self
            .stroke_plan(stroke)
            .map(|changes| {
                let world = self.session.history().document().world();
                let missing = world.planes().get(stroke.plane()).map_or(0, |plane| {
                    stroke
                        .cells()
                        .filter(|&[x, y]| {
                            heights::cell_height(plane, stroke.layer(), x, y).is_none()
                        })
                        .count()
                });
                let ruled = unclamped.unwrap_or(changes.len()).max(changes.len());
                SculptCounts {
                    at_end: stroke.len() - ruled - missing,
                    held: ruled - changes.len(),
                    undrawn: crate::workspace_render::undrawn_cells(&self.prepared, &changes),
                    changes,
                    missing,
                }
            })
            .map_err(|error| error.message().to_owned());
        Some(SculptPreview {
            goal,
            covered: stroke.len(),
            walkable: stroke.walkable(),
            plan,
        })
    }

    /// What the running Ramp or Cliff gesture's release would do: the
    /// engine's plan for the action it would record now, from the same
    /// code as the dispatch. A ramp samples its end height, and a cliff
    /// its bottom, for the tile the pointer is on now, as the release does.
    fn line_preview(&self) -> Option<LinePreview> {
        let line = self.tools.line_stroke()?;
        let world = self.session.history().document().world();
        let catalog = self.session.catalog();
        // A ramp's end height or a cliff's bottom, sampled as the release
        // samples it; on the pressed tile, the tool's own refusal.
        let far_height = line.far_height(world, catalog);
        let plan = far_height.clone().and_then(|far| {
            match line.shape() {
                LineShape::Ramp {
                    from_height,
                    check_walkable,
                } => self.session.ramp_changes(
                    line.plane(),
                    line.layer(),
                    &tilewright_editor_ui::ramp::Ramp {
                        from: line.from(),
                        to: line.to(),
                        radius: line.radius(),
                        from_height,
                        to_height: far,
                    },
                    check_walkable,
                    line.expected(),
                ),
                LineShape::Cliff { top, drop } => self.session.cliff_changes(
                    line.plane(),
                    line.layer(),
                    &tilewright_editor_ui::cliff::Cliff {
                        from: line.from(),
                        to: line.to(),
                        radius: line.radius(),
                        drop,
                        top,
                        bottom: far,
                    },
                    line.expected(),
                ),
            }
            .map_err(|error| error.message().to_owned())
        });
        let plan = plan.map(|changes| changes.into_iter().map(|(at, _, _)| at).collect());
        let undrawn = plan.as_ref().map_or_else(
            |_| Vec::new(),
            |changes: &Vec<[i64; 2]>| {
                crate::workspace_render::undrawn_cells(&self.prepared, changes)
            },
        );
        Some(LinePreview {
            from: line.from(),
            to: line.to(),
            radius: line.radius(),
            shape: line.shape(),
            far_height,
            plan,
            undrawn,
        })
    }

    /// The status line while hovering with the Fill or Replace rule.
    fn fill_status(&self) -> Option<String> {
        // On a hidden grid the status line says the edit would be refused.
        if self.terrain_hidden_status().is_some() {
            return None;
        }
        // A pause or a block keeps its own status line.
        if self.blocked.is_some() || !self.session.can_edit() {
            return None;
        }
        let action = match self.hovered_fill()? {
            Ok(action) => action,
            Err(reason) => return Some(reason),
        };
        let Action::FillTerrain {
            grid,
            x,
            y,
            proto,
            contiguous,
            by_terrain,
            ..
        } = &action
        else {
            return None;
        };
        let rule = if *contiguous { "Fill" } else { "Replace" };
        let proto = format!(
            "{}{}",
            terrain_words(self.session.world(), grid, proto.as_deref()),
            by_terrain_words(*by_terrain)
        );
        Some(match self.fill_changes() {
            Some(cells) => format!(
                "{rule} from ({x}, {y}) {proto}: {} cells to change; click to apply.{}",
                cells.len(),
                if self.preview_omitted {
                    " Too many cells to preview.".to_owned()
                } else if self.prepared.cell_slots().is_none() {
                    " Preview unavailable for this view.".to_owned()
                } else {
                    self.transition_words()
                }
            ),
            None => match self.hover.preview.as_ref().map(|preview| &preview.changes) {
                Some(Err(reason)) => format!("{rule} from ({x}, {y}) refused: {reason}"),
                _ => format!("{rule} from ({x}, {y}) {proto}"),
            },
        })
    }

    fn displayed_input_ready(&self) -> bool {
        self.presented_generation == Some(self.view.frame_revision)
            && self.presented_text_revision == self.tools.input_revision()
    }

    fn refresh_ui(&mut self) {
        self.rehover();
        self.refresh_fill_preview();
        let key = self.zone_view_key();
        if self.zone_view.as_ref().is_none_or(|view| view.key != key) {
            let tiles = zones::view_zones(self.session.world(), self.session.catalog())
                .into_iter()
                .map(|(at, zone)| (at, zone.to_owned()))
                .collect();
            self.zone_view = Some(ZoneView { key, tiles });
        }
        let mut ui = WorkspaceUi::new(self.ui.logical_size(), self.ui.size);
        self.frame_art.borrow_mut().clear();
        self.toolbar(&mut ui);
        self.sidebar(&mut ui);
        self.status_panel(&mut ui);
        // While a road is drawn, what it would refuse is laid out disabled.
        if self.tools.road().is_some() {
            for widget in &mut ui.widgets {
                if widget
                    .control
                    .as_ref()
                    .is_some_and(|control| !road_allows(control))
                {
                    widget.enabled = false;
                }
            }
        }
        for widget in &mut ui.widgets {
            if !widget.shared {
                let indent = if widget.thumbnail.is_some() || widget.swatch.is_some() {
                    crate::workspace_render::thumbnail_indent(widget.layout.height)
                } else {
                    0
                };
                widget.text = crate::workspace_render::fit_text(
                    &mut self.text,
                    &widget.text,
                    widget.layout.width.saturating_sub(indent),
                    widget.layout.height,
                );
            }
        }
        self.ui = ui;
    }

    /// The toolbar: one button per mode and command, each as wide as its
    /// label needs, so all of them and the notice after them fit the
    /// 720-pixel minimum window width.
    fn toolbar(&mut self, ui: &mut WorkspaceUi) {
        // Undo and Redo work in a view-only window too.
        let history = self.blocked.is_none() && self.session.can_prepare();
        let ready = self.blocked.is_none() && self.session.can_edit();
        let mode = self.tools.mode();
        let buttons = [
            ("Select", Control::Select, true, mode == ToolMode::Select),
            ("Move", Control::Move, true, mode == ToolMode::Move),
            ("Terrain", Control::Terrain, true, mode == ToolMode::Terrain),
            (
                "Place",
                Control::Place,
                !tools::object_palette(self.session.catalog()).is_empty(),
                mode == ToolMode::Place,
            ),
            ("Zone", Control::Zone, true, mode == ToolMode::Zone),
            ("Anchor", Control::Anchor, true, mode == ToolMode::Anchor),
            (
                "Clear",
                Control::Clear,
                self.session.selection().is_some(),
                false,
            ),
            (
                "Undo",
                Control::Undo,
                history && self.session.history().depths().0 > 0,
                false,
            ),
            (
                "Redo",
                Control::Redo,
                history && self.session.history().depths().1 > 0,
                false,
            ),
            (
                "Delete",
                Control::Delete,
                ready && self.selection_deletable(),
                false,
            ),
        ];
        let mut x = 8;
        for (label, control, enabled, active) in buttons {
            // The label's shaped width, the 8 px the row text keeps free and
            // a little air.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let width = self
                .text
                .layout(label, crate::workspace_render::text_size(32), None)
                .map_or(TOOLBAR_BUTTON_MAXIMUM, |layout| {
                    (layout.size()[0].ceil() as u32 + 12).min(TOOLBAR_BUTTON_MAXIMUM)
                });
            ui.widget(
                Rect {
                    x,
                    y: 8,
                    width,
                    height: 32,
                },
                label,
                Some(control),
                enabled,
                active,
            );
            x += width + 4;
        }
        if self.unsupported_runs > 0 {
            ui.widget(
                Rect {
                    x: x + 4,
                    y: 8,
                    width: ui.logical_size().0.saturating_sub(x + 14),
                    height: 32,
                },
                format!(
                    "Unsupported text: {} marks / fields read-only",
                    self.unsupported_runs
                ),
                None,
                true,
                false,
            );
        }
    }

    fn inspector_rows(&self) -> (UiRows, Vec<(usize, IdText)>) {
        let ready = self.blocked.is_none() && self.session.can_edit();
        let mode = self.tools.mode();
        let mut rows = Vec::new();
        let mut fits = Vec::new();
        let inspected = inspector::inspect(
            self.session.world(),
            self.session.catalog(),
            self.session.selection(),
            self.session.generation(),
            self.session.history().document().revision(),
        );
        rows.push(("Inspector".into(), None, true, false));
        rows.push(("Mouse wheel: more rows".into(), None, true, false));
        match inspected.selection {
            Some(SelectionSummary::Object {
                uid,
                prototype,
                plane,
                layer,
                at,
                movable,
                deletable,
            }) => {
                self.object_rows(
                    &mut rows,
                    &mut fits,
                    &inspected,
                    &SelectionSummary::Object {
                        uid,
                        prototype,
                        plane,
                        layer,
                        at,
                        movable,
                        deletable,
                    },
                );
            }
            Some(
                cell @ SelectionSummary::Cell {
                    plane, layer, x, y, ..
                },
            ) => {
                Self::cell_rows(&mut rows, &cell, self.session.world());
                self.cell_zone_rows(&mut rows, &mut fits, plane, layer, [x, y]);
                self.cell_anchor_rows(&mut rows, &mut fits, plane, layer, [x, y]);
            }
            None => rows.push((
                inspected
                    .reason
                    .unwrap_or("Select an object or terrain cell")
                    .into(),
                None,
                true,
                false,
            )),
        }
        self.zone_toggle_row(&mut rows);
        self.height_rows(&mut rows);
        // With the other view toggles, in every mode.
        self.layer_rows(&mut rows);
        self.turn_view_row(&mut rows);
        self.playback_rows(&mut rows);
        self.sculpt_rows(&mut rows);
        if mode == ToolMode::Terrain {
            self.brush_rows(&mut rows);
            self.favourite_rows(&mut rows, &mut fits, ready);
            rows.push(("Terrain palette".into(), None, true, false));
            // Each grid's values, then its Empty row when the catalog
            // grants erasing it, as the zone palette ends with Default.
            let erasable = tools::erase_palette(self.session.catalog());
            let palette = tools::terrain_palette(self.session.catalog());
            for (index, choice) in palette.iter().enumerate() {
                let grid = choice.grid.clone();
                self.terrain_row(&mut rows, &mut fits, choice.clone(), ready);
                let last = palette.get(index + 1).is_none_or(|next| next.grid != grid);
                if last && erasable.contains(&grid.as_str()) {
                    self.erase_row(&mut rows, &mut fits, &grid, ready);
                }
            }
            self.scatter_rows(&mut rows, ready);
            self.rule_rows(&mut rows);
            // Right after the Road row, the last rule: choosing or leaving
            // Road, or choosing a style, does not move the rule rows, as
            // choosing a terrain row does not. Other rows can still shift
            // as on main (a starred favourite's Move up row, a cleared
            // selection, the scroll stopping at the end of a long list).
            self.road_style_rows(&mut rows, ready);
            self.match_terrain_row(&mut rows);
            self.grade_rows(&mut rows);
        }
        if mode == ToolMode::Place {
            self.favourite_rows(&mut rows, &mut fits, ready);
            self.place_rows(&mut rows, &mut fits, ready);
            // The area eraser paints with the brush: its rows show while
            // Erase objects is chosen, below the palette, so choosing or
            // leaving the row never moves a row under the pointer.
            // So do they, and the scatter's own, while a scatter is chosen.
            if self.tools.erasing_objects() || self.scattering() {
                self.brush_rows(&mut rows);
            }
            self.scatter_setting_rows(&mut rows);
        }
        if mode == ToolMode::Zone {
            self.zone_rows(&mut rows, &mut fits, ready);
        }
        if mode == ToolMode::Anchor {
            self.anchor_rows(&mut rows, &mut fits, ready);
        }
        (rows, fits)
    }

    /// The terrain palette's row of `choice`, which a favourite of it
    /// repeats: its label, fitted later so the value it writes stays
    /// readable, and the control that chooses it.
    fn terrain_row(
        &self,
        rows: &mut UiRows,
        fits: &mut Vec<(usize, IdText)>,
        choice: tools::TerrainChoice,
        ready: bool,
    ) {
        let active = self.tools.terrain_choice() == Some(&choice);
        fits.push((
            rows.len(),
            IdText::Id {
                id: choice.prototype.clone(),
                variants: tools::terrain_label_variants(self.session.world(), &choice),
            },
        ));
        rows.push((
            tools::terrain_label(self.session.world(), &choice),
            Some(Control::Palette {
                grid: choice.grid,
                prototype: choice.prototype,
            }),
            ready,
            active,
        ));
    }

    /// The Empty row of grid `grid` ("Clear override" on a grid
    /// transitions draw into), after the grid's values: the brush, Fill,
    /// Replace and Road then erase it. The grid is fitted later, so the
    /// words stay readable.
    fn erase_row(
        &self,
        rows: &mut UiRows,
        fits: &mut Vec<(usize, IdText)>,
        grid: &str,
        ready: bool,
    ) {
        let words = tools::erase_words(self.session.world(), grid);
        fits.push((
            rows.len(),
            IdText::Id {
                id: grid.into(),
                variants: vec![
                    (String::new(), format!(" / {words}")),
                    (format!("{words}: "), String::new()),
                ],
            },
        ));
        rows.push((
            tools::erase_label(self.session.world(), grid),
            Some(Control::ErasePalette(grid.to_owned())),
            ready,
            self.tools.erase_choice() == Some(grid),
        ));
    }

    /// Terrain mode's Match by terrain toggle, after the rules: on or off,
    /// laid out only when the chosen terrain or Empty row is of the
    /// profile's transitions terrain layer, where it applies.
    fn match_terrain_row(&self, rows: &mut UiRows) {
        if !self.tools.match_terrain_offered(self.committed_world()) {
            return;
        }
        let on = self.tools.match_terrain();
        rows.push((
            format!("Match by terrain: {}  G", if on { "on" } else { "off" }),
            Some(Control::MatchTerrain),
            true,
            on,
        ));
    }

    /// Match by terrain's control and key: turn it on or off. Refused,
    /// saying why, outside Terrain mode, without terrain transitions, or
    /// when it does not apply to the chosen terrain (naming the grid it
    /// applies to).
    fn toggle_match_terrain(&mut self) -> Result<()> {
        if self.tools.mode() != ToolMode::Terrain {
            return Err(MATCH_TERRAIN_MODE.into());
        }
        let Some(layer) = tools::terrain_layer(self.committed_world()) else {
            return Err(MATCH_TERRAIN_NO_TRANSITIONS.into());
        };
        if !self.tools.match_terrain_offered(self.committed_world()) {
            return Err(match_terrain_elsewhere(layer));
        }
        // The hover stays: the fill preview is worked out again for the
        // action the toggle now makes.
        self.tools.set_match_terrain(!self.tools.match_terrain());
        Ok(())
    }

    /// The committed World: what a change made now is prepared against.
    fn committed_world(&self) -> &tilewright_source::World {
        self.session.history().document().world()
    }

    /// Outside Zone mode, the zone overlay toggle sits between the
    /// selection and the tool's own rows.
    fn zone_toggle_row(&self, rows: &mut UiRows) {
        if self.tools.mode() == ToolMode::Zone {
            return;
        }
        let shown = self.tools.zones_visible();
        // Outside Anchor mode the badges show with the zones.
        let badges = self.tools.mode() != ToolMode::Anchor;
        rows.push((
            match (shown, badges) {
                (true, true) => "Hide zones and badges  O",
                (false, true) => "Show zones and badges  O",
                (true, false) => "Hide zones  O",
                (false, false) => "Show zones  O",
            }
            .into(),
            Some(Control::ZoneOverlay),
            true,
            shown,
        ));
    }

    /// The selected cell's own rows: where it is, its value and its height.
    fn cell_rows(rows: &mut UiRows, cell: &SelectionSummary<'_>, world: &tilewright_source::World) {
        let SelectionSummary::Cell {
            plane,
            layer,
            grid,
            x,
            y,
            prototype,
        } = *cell
        else {
            return;
        };
        rows.push((format!("Cell {x},{y} / {grid}"), None, true, false));
        rows.push((format!("{plane} / layer {layer}"), None, true, false));
        rows.push((
            format!("Value: {}", prototype.unwrap_or("<empty>")),
            None,
            true,
            false,
        ));
        rows.push((
            heights::inspector_line(world, plane, layer, x, y),
            None,
            true,
            false,
        ));
        // How a move from the tile across each side is judged, by World's
        // movement rule; nothing without `movement` in the profile.
        let rule = world.profile().movement;
        let sides = world
            .planes()
            .get(plane)
            .map(|plane| movement::judged_sides(rule, plane, layer, [x, y, 1, 1]))
            .unwrap_or_default();
        for line in movement::inspector_lines(rule, sides.get(&[x, y])) {
            rows.push((line, None, true, false));
        }
    }

    /// The height tint toggle, in every mode after the zone toggle, and
    /// while the tint shows its legend: the range of the view's heights and
    /// the darkest and lightest band, each with its swatch.
    fn height_rows(&self, rows: &mut UiRows) {
        let shown = self.tools.heights_visible();
        rows.push((
            if shown {
                "Hide heights  H"
            } else {
                "Show heights  H"
            }
            .into(),
            Some(Control::HeightOverlay),
            true,
            shown,
        ));
        if shown {
            for (text, _) in self.height_legend() {
                rows.push((text, None, true, false));
            }
            let (rule, sides) = self.movement_view();
            for text in movement::legend(rule, &sides) {
                rows.push((text, None, true, false));
            }
        }
    }

    /// The Sculpt mode row, after the height rows in every mode, only when
    /// the catalog grants `editing.heights` (the toolbar is full at the
    /// minimum width), and in Sculpt mode its own rows: the granted range,
    /// the brush, the tools and the steps.
    fn sculpt_rows(&self, rows: &mut UiRows) {
        let Some(grant) = self.session.catalog().editing().heights else {
            return;
        };
        let sculpting = self.tools.mode() == ToolMode::Sculpt;
        rows.push((
            "Sculpt heights  U".into(),
            Some(Control::Sculpt),
            true,
            sculpting,
        ));
        if !sculpting {
            return;
        }
        rows.push((
            format!("Granted heights {} to {}", grant.min, grant.max),
            None,
            true,
            false,
        ));
        self.brush_rows(rows);
        for tool in SculptTool::ALL {
            rows.push((
                match tool {
                    SculptTool::Raise => "Raise: drag lifts each cell once",
                    SculptTool::Lower => "Lower: drag sinks each cell once",
                    SculptTool::Flatten => "Flatten: drag levels to the start tile",
                    SculptTool::Smooth => "Smooth: drag evens out heights",
                    SculptTool::Ramp => "Ramp: drag from start to end",
                    SculptTool::Cliff => "Cliff: drag along the top edge",
                }
                .into(),
                Some(Control::SculptTool(tool)),
                true,
                self.tools.sculpt_tool() == tool,
            ));
        }
        // Flatten sets one height, smooth has one strength, and a ramp and
        // a cliff sample both their heights: the steps are dimmed for them
        // and do nothing.
        let stepped = self.tools.sculpt_tool().stepped();
        for step in tools::SCULPT_STEPS {
            rows.push((
                format!("Step {step}  {step}"),
                Some(Control::SculptStep(step)),
                stepped,
                self.tools.sculpt_step() == step,
            ));
        }
        if self.tools.sculpt_tool() == SculptTool::Cliff {
            rows.push((
                format!("Low side: {}  I", side_words(self.tools.cliff_drop())),
                Some(Control::CliffSide),
                true,
                true,
            ));
        }
        self.walkable_row(rows);
    }

    /// The Keep walkable toggle of Sculpt mode and Grade road: on or off,
    /// or unavailable, saying why, when the World profile has no movement
    /// limits.
    fn walkable_row(&self, rows: &mut UiRows) {
        // A cliff's drop is what it draws: neither the clamp nor the
        // slope check applies, and the toggle stays as it is.
        if self.cliff_chosen() {
            rows.push((WALKABLE_NOT_FOR_CLIFF_ROW.into(), None, false, false));
            return;
        }
        // Nor for a road style without heights.
        if self.walkable_not_for_style().is_some() {
            rows.push((
                road_style_view::WALKABLE_NOT_FOR_STYLE_ROW.into(),
                None,
                false,
                false,
            ));
            return;
        }
        if self.walkable_unavailable() {
            rows.push((WALKABLE_UNAVAILABLE_ROW.into(), None, false, false));
            return;
        }
        let on = self.tools.keep_walkable();
        rows.push((
            format!("Keep walkable: {}  J", if on { "on" } else { "off" }),
            Some(Control::KeepWalkable),
            true,
            on,
        ));
    }

    /// Whether Sculpt mode's Cliff tool is chosen, for which Keep walkable
    /// does not apply.
    fn cliff_chosen(&self) -> bool {
        self.tools.mode() == ToolMode::Sculpt && self.tools.sculpt_tool() == SculptTool::Cliff
    }

    /// Whether Keep walkable is unavailable: the committed World's profile
    /// has no movement limits.
    fn walkable_unavailable(&self) -> bool {
        self.session
            .history()
            .document()
            .world()
            .profile()
            .movement
            .is_none()
    }

    /// Keep walkable's control and key: turn it on or off. Refused, saying
    /// why, without a height grant or movement limits.
    fn toggle_keep_walkable(&mut self) -> Result<()> {
        if self.session.catalog().editing().heights.is_none() {
            return Err(
                "Keep walkable needs editing.heights: the catalog grants no height edits.".into(),
            );
        }
        if self.cliff_chosen() {
            return Err(WALKABLE_NOT_FOR_CLIFF.into());
        }
        if let Some(reason) = self.walkable_not_for_style() {
            return Err(reason);
        }
        if self.walkable_unavailable() {
            return Err(WALKABLE_UNAVAILABLE.into());
        }
        self.tools.set_keep_walkable(!self.tools.keep_walkable());
        Ok(())
    }

    /// The height tint's legend rows ([`heights::legend`]), with the line
    /// about zone tints while they are drawn too (the zone overlay shows and
    /// a tile of the view has a zone), worded for Zone mode, where O does
    /// nothing.
    fn height_legend(&self) -> Vec<(String, Option<usize>)> {
        let zone_line =
            (self.tools.zones_visible() && !self.view_zone_tiles().is_empty()).then(|| {
                if self.tools.mode() == ToolMode::Zone {
                    heights::UNDER_ZONES_IN_ZONE_MODE
                } else {
                    heights::UNDER_ZONES
                }
            });
        heights::legend(self.height_view().0, zone_line)
    }

    /// The height range of the active view's tiles in the shown World and
    /// each tile's tint: none
    /// for a flat view, and none for tiles of chunks that do not exist.
    fn height_view(
        &self,
    ) -> (
        Option<heights::HeightRange>,
        std::collections::BTreeMap<[i64; 2], [f32; 4]>,
    ) {
        heights::tints(&heights::view_heights(
            self.session.world(),
            self.session.catalog(),
        ))
    }

    /// The profile's movement limits and how World's movement rule judges
    /// each side of the active view's tiles in the shown World, recomputed
    /// on every call like the
    /// tint, so edits show at once: see [`movement::judged_sides`].
    fn movement_view(
        &self,
    ) -> (
        Option<tilewright_source::Movement>,
        std::collections::BTreeMap<[i64; 2], movement::Sides>,
    ) {
        let world = self.session.world();
        let rule = world.profile().movement;
        let (plane, layer, bounds) = self.session.catalog().view();
        let sides = world
            .planes()
            .get(plane)
            .map(|plane| movement::judged_sides(rule, plane, layer, bounds))
            .unwrap_or_default();
        (rule, sides)
    }

    /// The selected tile's zone: its id (and whether it is the plane's
    /// default), the parent chain and the display name. The id and chain
    /// rows are fitted later so long ids keep their distinguishing tail.
    fn cell_zone_rows(
        &self,
        rows: &mut UiRows,
        fits: &mut Vec<(usize, IdText)>,
        plane: &str,
        layer: i32,
        [x, y]: [i64; 2],
    ) {
        let Some(plane) = self.session.world().planes().get(plane) else {
            return;
        };
        let Some(zone) = zones::tile_zone(plane, layer, x, y) else {
            rows.push(("Zone: none".into(), None, true, false));
            return;
        };
        let mut variants = Vec::new();
        if zone.from_default {
            variants.push(("Zone: ".into(), " (plane default)".into()));
        }
        variants.push(("Zone: ".into(), String::new()));
        fits.push((
            rows.len(),
            IdText::Id {
                id: zone.id.into(),
                variants,
            },
        ));
        rows.push((format!("Zone: {}", zone.id), None, true, false));
        fits.push((
            rows.len(),
            IdText::Path(
                zone.path
                    .iter()
                    .rev()
                    .map(|zone| (*zone).to_owned())
                    .collect(),
            ),
        ));
        // Outermost first, so the tile's own zone ends the line.
        let outward: Vec<&str> = zone.path.iter().rev().copied().collect();
        rows.push((format!("Path: {}", outward.join(" > ")), None, true, false));
        rows.push((
            format!(
                "Zone name: {}",
                zone.name
                    .map_or_else(|| "none".into(), stored_breaks_marked)
            ),
            None,
            true,
            false,
        ));
    }

    /// The anchors on the selected tile, sorted by id, each with how many
    /// portals in the world name it. Only the view's own plane and layer
    /// can be selected, so these are that plane's anchors on that layer.
    fn cell_anchor_rows(
        &self,
        rows: &mut UiRows,
        fits: &mut Vec<(usize, IdText)>,
        plane: &str,
        layer: i32,
        at: [i64; 2],
    ) {
        let world = self.session.world();
        let Some(source) = world.planes().get(plane) else {
            return;
        };
        let here = anchors::tile_anchors(source, layer, at);
        if here.is_empty() {
            rows.push(("Anchors here: none".into(), None, true, false));
            return;
        }
        let facts = self.anchor_view();
        for id in here.iter().take(MAXIMUM_TILE_ANCHORS) {
            let named = facts.count(id);
            let suffix = format!(", {}", anchors::portal_count(named));
            id_row(
                rows,
                fits,
                id,
                vec![
                    ("Anchor here: ".into(), suffix),
                    ("Anchor: ".into(), format!(" ({named})")),
                    ("Anchor: ".into(), String::new()),
                ],
                None,
                true,
                false,
            );
        }
        if here.len() > MAXIMUM_TILE_ANCHORS {
            rows.push((
                format!(
                    "{} more anchors on this tile",
                    here.len() - MAXIMUM_TILE_ANCHORS
                ),
                None,
                true,
                false,
            ));
        }
    }

    /// Anchor mode: what the badges mean, the anchor editing rows when the
    /// catalog grants them, then every anchor of the view's plane, sorted
    /// by id, with its layer, position, whether it is in view and how many
    /// portals name it. At most 256 anchors are listed.
    fn anchor_rows(&self, rows: &mut UiRows, fits: &mut Vec<(usize, IdText)>, ready: bool) {
        let world = self.session.world();
        let catalog = self.session.catalog();
        let (plane, layer, _) = catalog.view();
        let edit = catalog.editing().anchors.edit;
        rows.push((ANCHOR_LEGEND.into(), None, true, false));
        rows.push((PORTAL_LEGEND.into(), None, true, false));
        let Some(source) = world.planes().get(plane) else {
            return;
        };
        let facts = self.anchor_view();
        let selected = match self.session.selection() {
            Some(SelectionKey::Cell {
                plane: p,
                layer: l,
                x,
                y,
                ..
            }) if catalog.tile_in_active_view(p, *l, *x, *y) => Some([*x, *y]),
            _ => None,
        };
        if edit {
            rows.push(match selected {
                Some([x, y]) => (
                    format!("New anchor at ({x}, {y})"),
                    Some(Control::AnchorCreate),
                    ready,
                    self.tools.anchor_draft().is_some(),
                ),
                None => (
                    "New anchor: select a tile first".into(),
                    Some(Control::AnchorCreate),
                    false,
                    false,
                ),
            });
        } else {
            rows.push(("Anchor editing not granted".into(), None, false, false));
        }
        let chosen = self
            .tools
            .anchor_choice()
            .and_then(|id| source.anchors.get_key_value(id));
        if let Some((id, anchor)) = chosen {
            self.chosen_anchor_rows(rows, fits, (id, *anchor), selected, ready);
        } else if !source.anchors.is_empty() {
            rows.push(("Choose an anchor below".into(), None, true, false));
        }
        if edit {
            rows.push((ANCHOR_IDS_FIXED.into(), None, true, false));
            for line in ANCHOR_RENAME_HINT {
                rows.push((line.into(), None, true, false));
            }
        }
        let total = source.anchors.len();
        rows.push((format!("Anchors: {total} in the plane"), None, true, false));
        if total > MAXIMUM_LISTED_ANCHORS {
            rows.push((
                format!("First {MAXIMUM_LISTED_ANCHORS} anchors shown"),
                None,
                true,
                false,
            ));
        }
        for (id, anchor) in source.anchors.iter().take(MAXIMUM_LISTED_ANCHORS) {
            let [x, y] = anchor.at;
            let in_view = anchor.layer == layer && catalog.tile_in_active_view(plane, layer, x, y);
            let named = facts.count(id);
            let seen = if in_view { "in view" } else { "not in view" };
            let portals = anchors::portal_count(named);
            let long = format!(" = layer {} ({x}, {y}), {seen}, {portals}", anchor.layer);
            fits.push((
                rows.len(),
                IdText::Id {
                    id: id.clone(),
                    variants: vec![
                        (String::new(), long.clone()),
                        (String::new(), format!(" ({x}, {y}), {seen}, {portals}")),
                        (String::new(), format!(" ({x}, {y}), {portals}")),
                        (String::new(), format!(", {portals}")),
                        (String::new(), String::new()),
                    ],
                },
            ));
            rows.push((
                format!("{id}{long}"),
                Some(Control::AnchorChoose(id.clone())),
                ready,
                self.tools.anchor_choice() == Some(id.as_str()),
            ));
        }
    }

    /// The chosen anchor: its fixed id, place and the portals that name it,
    /// then, with the grant, its move and delete rows; a disabled row says
    /// why.
    fn chosen_anchor_rows(
        &self,
        rows: &mut UiRows,
        fits: &mut Vec<(usize, IdText)>,
        (id, anchor): (&str, tilewright_source::Anchor),
        selected: Option<[i64; 2]>,
        ready: bool,
    ) {
        let catalog = self.session.catalog();
        let (plane, _, _) = catalog.view();
        let [x, y] = anchor.at;
        let in_view = catalog.tile_in_active_view(plane, anchor.layer, x, y);
        id_row(
            rows,
            fits,
            id,
            vec![
                ("Anchor ".into(), " (id is fixed)".into()),
                ("Anchor ".into(), String::new()),
            ],
            None,
            true,
            false,
        );
        rows.push((
            format!(
                "Layer {} at ({x}, {y}), {}",
                anchor.layer,
                if in_view { "in view" } else { "not in view" }
            ),
            None,
            true,
            false,
        ));
        let facts = self.anchor_view();
        let holders = facts.named.get(id).map_or(&[][..], Vec::as_slice);
        if holders.is_empty() {
            rows.push(("Named by no portal".into(), None, true, false));
        } else {
            rows.push((
                format!("Named by {}:", anchors::portal_count(holders.len())),
                None,
                true,
                false,
            ));
            for holder in holders.iter().take(anchors::MAXIMUM_NAMED) {
                rows.push((holder.clone(), None, true, false));
            }
            if holders.len() > anchors::MAXIMUM_NAMED {
                rows.push((
                    format!("and {} more", holders.len() - anchors::MAXIMUM_NAMED),
                    None,
                    true,
                    false,
                ));
            }
        }
        if !catalog.editing().anchors.edit {
            return;
        }
        rows.push(match (in_view, selected) {
            (false, _) => (
                "Move: only an anchor in view".into(),
                Some(Control::AnchorMove),
                false,
                false,
            ),
            (true, Some(tile)) if tile != anchor.at => (
                format!("Move here: ({}, {})", tile[0], tile[1]),
                Some(Control::AnchorMove),
                ready,
                false,
            ),
            (true, _) => (
                "Move: select its new tile".into(),
                Some(Control::AnchorMove),
                false,
                false,
            ),
        });
        rows.push(if holders.is_empty() {
            (
                "Delete anchor (unreferenced)".into(),
                Some(Control::AnchorDelete),
                ready,
                false,
            )
        } else {
            (
                format!(
                    "Delete: {} {} it",
                    anchors::portal_count(holders.len()),
                    if holders.len() == 1 { "names" } else { "name" }
                ),
                Some(Control::AnchorDelete),
                false,
                false,
            )
        });
    }

    /// Whether an overlay that needs the World's draw order (zone tints or
    /// a stroke preview) is wanted now but cannot be drawn because the cell
    /// slots are unavailable. Badges are drawn above the World and need no
    /// slots, so Anchor mode alone never reports this.
    fn overlay_unavailable(&self) -> bool {
        (self.tools.zones_visible()
            || self.tools.heights_visible()
            || self.tools.stroking()
            || self.fill_changes().is_some()
            || self.stamp_preview().is_some()
            || self.capture_dragging())
            && self.prepared.cell_slots().is_none()
    }

    /// The anchor facts of the shown World: those computed at the last
    /// rebuild while they are current, else computed now.
    fn anchor_view(&self) -> std::borrow::Cow<'_, AnchorView> {
        match &self.anchor_view {
            Some(view) if view.key == self.session.world().source_digest() => {
                std::borrow::Cow::Borrowed(view)
            }
            _ => std::borrow::Cow::Owned(AnchorView::of(
                self.session.world(),
                self.session.catalog(),
                &self.view.hidden_layers,
            )),
        }
    }

    fn zone_view_key(&self) -> ([u8; 32], u64) {
        (
            self.session.world().source_digest(),
            self.view.frame_revision,
        )
    }

    /// The zones of the in-view tiles: this redraw's computation when it is
    /// current, else computed now.
    fn view_zone_tiles(&self) -> std::borrow::Cow<'_, [([i64; 2], String)]> {
        match &self.zone_view {
            Some(view) if view.key == self.zone_view_key() => {
                std::borrow::Cow::Borrowed(&view.tiles)
            }
            _ => std::borrow::Cow::Owned(
                zones::view_zones(self.session.world(), self.session.catalog())
                    .into_iter()
                    .map(|(at, zone)| (at, zone.to_owned()))
                    .collect(),
            ),
        }
    }

    /// The tint of every zone the view's plane defines in the shown World:
    /// a zone's colour depends only on the plane's zone definitions, never
    /// on a stroke, the tiles' zones or what is in view. A change that
    /// creates or deletes a zone can move other zones' tints, and the
    /// legend, the overlay and the swatches all follow it, and follow its
    /// Undo too.
    fn zone_tints(&self) -> std::collections::BTreeMap<String, usize> {
        self.session
            .world()
            .planes()
            .get(self.session.catalog().view().0)
            .map(|plane| {
                zones::plane_tints(plane)
                    .into_iter()
                    .map(|(zone, tint)| (zone.to_owned(), tint))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Zone mode: the brush, then the zone legend and palette in one list.
    /// Each zone of the plane is a row, sorted by id, with its display name
    /// and how many tiles of the view it holds, and its overlay tint as a
    /// swatch. With the paint grant a row chooses the zone to paint; the
    /// last row paints the default zone (empties the cells). At most 256
    /// zones are listed.
    fn zone_rows(&self, rows: &mut UiRows, fits: &mut Vec<(usize, IdText)>, ready: bool) {
        let world = self.session.world();
        let catalog = self.session.catalog();
        let paint = catalog.editing().zones.paint;
        let manage = catalog.editing().zones.manage;
        if paint {
            self.brush_rows(rows);
        }
        let tiles = self.view_zone_tiles();
        let counts = zones::tile_counts(tiles.iter().map(|(_, zone)| zone.as_str()));
        let tints = self.zone_tints();
        let (plane, _, _) = catalog.view();
        let plane = world.planes().get(plane);
        let palette = tools::zone_palette(world, catalog);
        let total = plane.map_or(0, |plane| plane.zones.len());
        rows.push((
            format!("Zones: {} of {total} in view (tiles)", counts.len()),
            None,
            true,
            false,
        ));
        if total > palette.len() {
            rows.push((
                format!("First {} zones shown", palette.len()),
                None,
                true,
                false,
            ));
        }
        for zone in palette {
            let name = plane
                .and_then(|plane| zones::display_name(plane, zone))
                .map_or_else(|| "no display name".into(), stored_breaks_marked);
            let shared = tints
                .get(zone)
                .is_some_and(|tint| tints.values().filter(|other| *other == tint).count() > 1);
            let shared = if shared { ", shared tint" } else { "" };
            let (long, count) = match counts.get(zone) {
                Some(count) => (
                    format!(" = {name} ({count}){shared}"),
                    format!(" ({count})"),
                ),
                None => (
                    format!(" = {name}, not in view{shared}"),
                    ", not in view".into(),
                ),
            };
            fits.push((
                rows.len(),
                IdText::Id {
                    id: zone.into(),
                    variants: vec![
                        (String::new(), long.clone()),
                        (String::new(), count),
                        (String::new(), String::new()),
                    ],
                },
            ));
            let choice = ZoneChoice::Zone(zone.to_owned());
            let active = (paint || manage) && self.tools.zone_choice() == Some(&choice);
            rows.push((
                format!("{zone}{long}"),
                Some(Control::ZonePalette(choice)),
                ready && (paint || manage),
                active,
            ));
        }
        let default = plane.and_then(|plane| plane.default_zone.as_deref());
        if let Some(zone) = default {
            fits.push((
                rows.len(),
                IdText::Id {
                    id: zone.into(),
                    variants: vec![
                        ("Default zone (clear): ".into(), String::new()),
                        ("Default: ".into(), String::new()),
                    ],
                },
            ));
        }
        rows.push((
            default.map_or_else(
                || "No zone (clear cells)".into(),
                |zone| format!("Default zone (clear): {zone}"),
            ),
            Some(Control::ZonePalette(ZoneChoice::Default)),
            ready && paint,
            paint && self.tools.zone_choice() == Some(&ZoneChoice::Default),
        ));
        if !paint {
            rows.push(("Zone painting not granted".into(), None, false, false));
        }
        if manage {
            self.zone_manage_rows(rows, fits, ready);
        }
    }

    /// With `editing.zones.manage`: the chosen zone's inspector (its fixed
    /// id, display name, parent, use, properties) with its edits, then the
    /// rows that start a new zone. Rows naming a zone id are fitted later.
    fn zone_manage_rows(&self, rows: &mut UiRows, fits: &mut Vec<(usize, IdText)>, ready: bool) {
        let world = self.session.world();
        let catalog = self.session.catalog();
        let plane = world.planes().get(catalog.view().0);
        let chosen = match self.tools.zone_choice() {
            Some(ZoneChoice::Zone(zone)) => plane.and_then(|plane| {
                plane
                    .zones
                    .get_key_value(zone)
                    .map(|(id, definition)| (plane, id.as_str(), definition))
            }),
            _ => None,
        };
        let Some((plane, id, zone)) = chosen else {
            rows.push(("Choose a zone above to manage it".into(), None, true, false));
            rows.push((
                "New top-level zone".into(),
                Some(Control::ZoneCreate(None)),
                ready,
                false,
            ));
            rows.push((ZONE_IDS_FIXED.into(), None, true, false));
            return;
        };
        id_row(
            rows,
            fits,
            id,
            vec![
                ("Zone ".into(), " (id is fixed)".into()),
                ("Zone ".into(), String::new()),
            ],
            None,
            true,
            false,
        );
        let name = match (&zone.name, zones::display_name(plane, id)) {
            (Some(name), _) => format!("Name: {}", stored_breaks_marked(name)),
            (None, Some(inherited)) => {
                rows.push(("Name: none".into(), None, true, false));
                format!("Inherits: {}", stored_breaks_marked(inherited))
            }
            (None, None) => "Name: none".into(),
        };
        rows.push((name, None, true, false));
        rows.push((
            "Edit display name".into(),
            Some(Control::ZoneName),
            ready,
            self.tools.zone_draft_target() == Some((tools::ZoneDraft::Name, Some(id))),
        ));
        self.zone_parent_rows(rows, fits, zone, ready);
        let usage = self.zone_use_rows(rows, fits, plane, (id, zone));
        if usage.unused() {
            rows.push((
                "Delete zone (unused)".into(),
                Some(Control::ZoneDelete),
                ready,
                false,
            ));
        } else {
            rows.push((
                "Delete: not while in use".into(),
                Some(Control::ZoneDelete),
                false,
                false,
            ));
            for reason in usage.short_reasons() {
                rows.push((format!("In use: {reason}"), None, true, false));
            }
        }
        id_row(
            rows,
            fits,
            id,
            vec![("New zone under ".into(), String::new())],
            Some(Control::ZoneCreate(Some(id.to_owned()))),
            ready,
            false,
        );
        rows.push((
            "New top-level zone".into(),
            Some(Control::ZoneCreate(None)),
            ready,
            false,
        ));
        rows.push((ZONE_IDS_FIXED.into(), None, true, false));
    }

    /// The chosen zone's parent, and when listed its choices: no parent,
    /// then every zone but itself and its descendants.
    fn zone_parent_rows(
        &self,
        rows: &mut UiRows,
        fits: &mut Vec<(usize, IdText)>,
        zone: &tilewright_source::Zone,
        ready: bool,
    ) {
        let open = self.tools.parent_choices_open();
        match zone.parent.as_deref() {
            Some(parent) => id_row(
                rows,
                fits,
                parent,
                vec![
                    ("Parent: ".into(), " (change)".into()),
                    ("Parent: ".into(), String::new()),
                ],
                Some(Control::ZoneParents),
                ready,
                open,
            ),
            None => rows.push((
                "Parent: none (change)".into(),
                Some(Control::ZoneParents),
                ready,
                open,
            )),
        }
        if let Some(choices) = self.tools.parent_choices() {
            rows.push((
                "No parent (top level)".into(),
                Some(Control::ZoneParent(None)),
                ready && zone.parent.is_some(),
                zone.parent.is_none(),
            ));
            for candidate in &choices.zones {
                let candidate = candidate.as_str();
                let current = zone.parent.as_deref() == Some(candidate);
                id_row(
                    rows,
                    fits,
                    candidate,
                    vec![("Under ".into(), String::new())],
                    Some(Control::ZoneParent(Some(candidate.to_owned()))),
                    ready && !current,
                    current,
                );
            }
            if choices.total > choices.zones.len() {
                rows.push((
                    format!(
                        "First {} of {} zones shown",
                        choices.zones.len(),
                        choices.total
                    ),
                    None,
                    true,
                    false,
                ));
            }
        }
    }

    /// What keeps World from deleting the chosen zone, one fact per row, so
    /// a disabled Delete has its reasons in view, then its properties
    /// (read-only).
    fn zone_use_rows<'w>(
        &self,
        rows: &mut UiRows,
        fits: &mut Vec<(usize, IdText)>,
        plane: &'w tilewright_source::Plane,
        (id, zone): (&str, &tilewright_source::Zone),
    ) -> zones::ZoneUse<'w> {
        let layer = self.session.catalog().view().1;
        let (mut in_view, mut explicit) = (0, 0);
        for ([x, y], tile) in self.view_zone_tiles().iter() {
            if tile == id {
                in_view += 1;
                if zones::cell_zone(plane, layer, *x, *y) == Some(id) {
                    explicit += 1;
                }
            }
        }
        // What keeps World from deleting the zone, one fact per row, so a
        // disabled Delete below has its reasons in view.
        let usage = zones::zone_use(plane, id);
        let tiles = |count: usize| {
            if count == 1 {
                "1 tile".to_owned()
            } else {
                format!("{count} tiles")
            }
        };
        rows.push((
            format!("Shown on {} in view", tiles(in_view)),
            None,
            true,
            false,
        ));
        if in_view > explicit {
            // Empty cells show the plane's default zone without holding it.
            rows.push((
                format!("{} of them as the plane default", in_view - explicit),
                None,
                true,
                false,
            ));
        }
        // Every chunk of every layer of the plane, not just the view.
        rows.push((
            if usage.tiles == 0 {
                "Held by no tile in the plane".to_owned()
            } else {
                format!("Held by {} in the plane", tiles(usage.tiles))
            },
            None,
            true,
            false,
        ));
        if usage.layers > 1 {
            rows.push((format!("on {} layers", usage.layers), None, true, false));
        }
        if usage.listed > 0 {
            rows.push((
                if usage.listed == 1 {
                    "Listed by 1 chunk palette, no tile".to_owned()
                } else {
                    format!("Listed by {} chunk palettes, no tile", usage.listed)
                },
                None,
                true,
                false,
            ));
        }
        match usage.children.as_slice() {
            [] => rows.push(("No child zones".into(), None, true, false)),
            [child] => id_row(
                rows,
                fits,
                child,
                vec![("Child zone: ".into(), String::new())],
                None,
                true,
                false,
            ),
            children => rows.push((format!("{} child zones", children.len()), None, true, false)),
        }
        if usage.default {
            rows.push(("It is the plane's default zone".into(), None, true, false));
        }
        let properties = zones::properties(zone);
        for (name, value) in properties.iter().take(MAXIMUM_PROPERTY_ROWS) {
            rows.push((
                format!("Property {name} = {value} (read-only)"),
                None,
                true,
                false,
            ));
        }
        if properties.len() > MAXIMUM_PROPERTY_ROWS {
            rows.push((
                format!(
                    "{} more properties not shown",
                    properties.len() - MAXIMUM_PROPERTY_ROWS
                ),
                None,
                true,
                false,
            ));
        }
        usage
    }

    /// The Place palette: one row per placeable prototype the filter keeps,
    /// sorted by prototype id, the chosen one marked when it is shown. The
    /// sidebar gives each row its prototype's thumbnail.
    fn place_rows(&self, rows: &mut UiRows, fits: &mut Fits, ready: bool) {
        let catalog = self.session.catalog();
        let total = tools::object_palette(catalog).len();
        if total == 0 {
            rows.push((NOTHING_TO_PLACE.into(), None, false, false));
            return;
        }
        let palette = self.tools.filtered_palette(catalog);
        rows.push((
            if self.tools.palette_filter().is_empty() {
                "Place palette: click a tile".into()
            } else {
                format!("Place palette: {} of {total} match", palette.len())
            },
            None,
            true,
            false,
        ));
        // Erase objects first, as Terrain mode's Empty row is a choice in
        // its palette: a press-drag then erases instead of a click placing.
        rows.push((
            if self.tools.palette_filter().is_empty() {
                area_erase_view::ERASE_OBJECTS_ROW
            } else {
                area_erase_view::ERASE_FILTERED_ROW
            }
            .into(),
            Some(Control::EraseObjects),
            ready,
            self.tools.erasing_objects(),
        ));
        if palette.is_empty() {
            rows.push((NO_PALETTE_MATCH.into(), None, false, false));
        }
        for proto in palette {
            self.place_row(rows, proto, ready);
            self.look_rows(rows, fits, proto, ready);
            self.scatter_prototype_row(rows, proto, ready);
        }
        self.stamp_rows(rows, ready);
        self.scatter_preset_rows(rows, fits, ready);
    }

    /// Place mode's stamps, after the prototype palette and only when the
    /// catalog has `editing.stamps`: one row per stamp the filter keeps, in
    /// name order, naming how many objects it puts down; choosing one makes
    /// a tile click put the whole stamp down.
    fn stamp_rows(&self, rows: &mut UiRows, ready: bool) {
        let catalog = self.session.catalog();
        let total = catalog.editing().stamps.len();
        if total == 0 {
            return;
        }
        let shown = self.tools.filtered_stamps(catalog);
        rows.push((
            if self.tools.palette_filter().is_empty() {
                "Stamps: R turns, M mirrors".into()
            } else {
                format!("Stamps: {} of {total} match", shown.len())
            },
            None,
            true,
            false,
        ));
        for name in shown {
            let count = catalog.editing().stamps[name].objects.len();
            rows.push((
                // The count first, so a long name is cut, never the count.
                format!("{}: {name}", objects_words(count)),
                Some(Control::StampPalette(name.to_owned())),
                ready,
                self.tools.stamp_choice() == Some(name),
            ));
        }
    }

    /// The Place palette's row of prototype `proto`, which a favourite of
    /// it repeats.
    fn place_row(&self, rows: &mut UiRows, proto: &str, ready: bool) {
        let layer = self
            .session
            .catalog()
            .editing()
            .objects
            .get(proto)
            .map_or("", |grant| grant.layer.as_str());
        rows.push((
            format!("{proto} / {layer}"),
            Some(Control::PlacePalette(proto.to_owned())),
            ready,
            // While a stamp is chosen a click stamps: no prototype row, nor
            // its favourite copy, is marked.
            // So is none while Erase objects or a scatter is chosen.
            !self.tools.stamp_chosen()
                && !self.tools.erasing_objects()
                && self.tools.object_scatter().is_none()
                && self.tools.placement_choice() == Some(proto),
        ));
    }

    /// Terrain mode's scatter palettes, after the terrain palette and only
    /// when the catalog has `editing.palettes`: each row names its grid,
    /// its name and its weighted values; choosing one makes the brush
    /// scatter it.
    fn scatter_rows(&self, rows: &mut UiRows, ready: bool) {
        let palettes = &self.session.catalog().editing().palettes;
        if palettes.is_empty() {
            return;
        }
        rows.push(("Scatter palettes".into(), None, true, false));
        for name in palettes.keys() {
            self.scatter_row(rows, name, ready);
        }
    }

    /// The row of catalog scatter palette `name`, which a favourite of it
    /// repeats: its grid, its name and its weighted values.
    fn scatter_row(&self, rows: &mut UiRows, name: &str, ready: bool) {
        let Some(palette) = self.session.catalog().editing().palettes.get(name) else {
            return;
        };
        let entries: Vec<String> = palette
            .entries
            .iter()
            .map(|(value, weight)| format!("{value} {weight}"))
            .collect();
        rows.push((
            format!("{} / {name}: {}", palette.grid, entries.join(", ")),
            Some(Control::ScatterPalette(name.to_owned())),
            ready,
            self.tools.scatter_choice() == Some(name),
        ));
    }

    /// Terrain mode's rules, after the palette: the brush drags, fill and
    /// replace click. The current one is also named in the rule row above
    /// the scrolled rows.
    fn rule_rows(&self, rows: &mut UiRows) {
        for rule in TerrainRule::ALL {
            rows.push((
                match rule {
                    TerrainRule::Brush => "Brush: drag paints",
                    TerrainRule::Fill => "Fill: click fills the joined area",
                    TerrainRule::Replace => "Replace: click, every match in view",
                    TerrainRule::Road => "Road: click points, Enter builds",
                }
                .into(),
                Some(Control::TerrainRule(rule)),
                true,
                self.tools.terrain_rule() == rule,
            ));
        }
    }

    /// Terrain mode's Grade road rows, after the rules: what the last
    /// road built is, or why grading is unavailable, then one row per
    /// grade, laid out disabled while it is unavailable (and, by the road
    /// fence, while a road is drawn).
    fn grade_rows(&self, rows: &mut UiRows) {
        let unavailable = self.grade_unavailable();
        rows.push((
            match (&unavailable, self.graded_road()) {
                (Some((row, _)), _) => (*row).to_owned(),
                (None, Some(road)) => grade_label(road.first(), road.cells().len()),
                (None, None) => GRADE_NO_ROAD_ROW.to_owned(),
            },
            None,
            true,
            false,
        ));
        for grade in RoadGrade::ALL {
            rows.push((
                match grade {
                    RoadGrade::Flatten => "Grade road: Flatten  L",
                    RoadGrade::Smooth => "Grade road: Smooth  E",
                }
                .into(),
                Some(Control::GradeRoad(grade)),
                unavailable.is_none(),
                false,
            ));
        }
        // Only with a height grant, so the rows without one stay as they
        // were.
        if self.session.catalog().editing().heights.is_some() {
            self.walkable_row(rows);
        }
    }

    fn brush_rows(&self, rows: &mut UiRows) {
        // Fill and replace use no brush, and a road style draws its own
        // width: the rows stay, unavailable.
        let style = self.chosen_road_style();
        let brushing = !self.tools.filling() && style.is_none();
        let brush = self.tools.brush();
        rows.push((
            match style {
                Some((name, style)) => {
                    let width = u32::from(style.radius) * 2 + 1;
                    format!("Brush: style {name}, square {width}x{width}")
                }
                None => format!(
                    "Brush: {} {}x{}",
                    brush.shape.as_str(),
                    brush.diameter(),
                    brush.diameter()
                ),
            },
            None,
            true,
            false,
        ));
        rows.push((
            "Brush smaller  [".into(),
            Some(Control::BrushSize(-1)),
            brushing && brush.radius > 0,
            false,
        ));
        rows.push((
            "Brush larger  ]".into(),
            Some(Control::BrushSize(1)),
            brushing && brush.radius < tilewright_editor_ui::brush::MAXIMUM_RADIUS,
            false,
        ));
        rows.push((
            format!("Use {} brush  B", brush.toggled_shape().shape.as_str()),
            Some(Control::BrushShape),
            brushing,
            false,
        ));
    }

    /// The selected object's portal: where it leads, and with the
    /// catalog's `portal` grant the ways to set or clear it: an anchor from
    /// a list, a tile picked in the view, a typed location, or none.
    fn portal_rows(
        &self,
        rows: &mut UiRows,
        fits: &mut Vec<(usize, IdText)>,
        uid: &str,
        plane: &str,
    ) {
        let ready = self.blocked.is_none() && self.session.can_edit();
        let world = self.session.world();
        let granted = self.session.catalog().can_edit_portal(world, uid);
        let portal = world.object(uid).and_then(|object| object.portal.as_ref());
        let target = portal.map(|portal| anchors::resolve(plane, portal));
        self.portal_target_rows(rows, fits, target.as_ref(), granted);
        if !granted {
            return;
        }
        let step = self
            .tools
            .portal_step()
            .filter(|(object, _)| *object == uid)
            .map(|(_, step)| step);
        let listing = step == Some(PortalStep::Anchors);
        rows.push((
            if listing {
                "Target an anchor: hide the list".into()
            } else {
                "Target an anchor".into()
            },
            Some(Control::PortalAnchors),
            ready,
            listing,
        ));
        if listing {
            self.portal_anchor_rows(rows, fits, uid, target.as_ref(), ready);
        }
        let picking = step == Some(PortalStep::PickTile);
        rows.push((
            if picking {
                "Click a tile in the view (Esc ends)".into()
            } else {
                "Target a tile in view".into()
            },
            Some(Control::PortalPick),
            ready,
            picking,
        ));
        rows.push((
            "Type a location".into(),
            Some(Control::PortalLocation),
            ready,
            self.tools.portal_draft() == Some(uid),
        ));
        rows.push((
            if portal.is_some() {
                "Clear portal".into()
            } else {
                "Clear portal: it has none".into()
            },
            Some(Control::PortalClear),
            ready && portal.is_some(),
            false,
        ));
    }

    /// Where the selected object's portal leads: `Portal: none` (only when
    /// its portal may be edited), a location, or an anchor and its place.
    fn portal_target_rows(
        &self,
        rows: &mut UiRows,
        fits: &mut Vec<(usize, IdText)>,
        target: Option<&anchors::Target<'_>>,
        granted: bool,
    ) {
        let world = self.session.world();
        match target {
            None if granted => rows.push(("Portal: none".into(), None, true, false)),
            None => {}
            Some(&anchors::Target::Location { plane, layer, at }) => rows.push((
                format!(
                    "Portal: to {}, layer {layer}, ({}, {})",
                    anchors::short(plane),
                    at[0],
                    at[1]
                ),
                None,
                true,
                false,
            )),
            Some(&anchors::Target::Anchor { plane, anchor }) => {
                id_row(
                    rows,
                    fits,
                    anchor,
                    // The next row names its plane, layer and tile.
                    vec![
                        ("Portal: to anchor ".into(), String::new()),
                        ("Portal: ".into(), String::new()),
                    ],
                    None,
                    true,
                    false,
                );
                let location = world
                    .planes()
                    .get(plane)
                    .and_then(|source| source.anchors.get(anchor))
                    .map_or_else(
                        || "Not defined in its plane".to_owned(),
                        |found| {
                            format!(
                                "at {}, layer {}, ({}, {})",
                                anchors::short(plane),
                                found.layer,
                                found.at[0],
                                found.at[1]
                            )
                        },
                    );
                rows.push((location, None, true, false));
            }
        }
    }

    /// The anchors the selected object's portal may target: a hint naming
    /// the object, the real total, then the anchors grouped by plane, the
    /// view's plane first, at most 256. The one the portal names is marked.
    fn portal_anchor_rows(
        &self,
        rows: &mut UiRows,
        fits: &mut Vec<(usize, IdText)>,
        uid: &str,
        current: Option<&anchors::Target<'_>>,
        ready: bool,
    ) {
        let world = self.session.world();
        id_row(
            rows,
            fits,
            uid,
            vec![
                ("Portal of ".into(), ": choose an anchor".into()),
                ("Portal of ".into(), String::new()),
            ],
            None,
            true,
            false,
        );
        let (listed, total) = portals::target_anchors(world, self.session.catalog());
        rows.push((
            match total {
                0 => "No anchor in the world".into(),
                1 => "1 anchor in the world".into(),
                _ => format!("{total} anchors in the world"),
            },
            None,
            true,
            false,
        ));
        if total > listed.len() {
            rows.push((
                format!("First {} anchors shown", listed.len()),
                None,
                true,
                false,
            ));
        }
        let mut shown_plane = None;
        for found in listed {
            if shown_plane != Some(found.plane) {
                shown_plane = Some(found.plane);
                id_row(
                    rows,
                    fits,
                    found.plane,
                    vec![("Plane ".into(), ":".into())],
                    None,
                    true,
                    false,
                );
            }
            let [x, y] = found.at;
            let named = current
                == Some(&anchors::Target::Anchor {
                    plane: found.plane,
                    anchor: found.anchor,
                });
            id_row(
                rows,
                fits,
                found.anchor,
                vec![
                    (
                        String::new(),
                        format!(" = layer {} ({x}, {y})", found.layer),
                    ),
                    (String::new(), format!(" ({x}, {y})")),
                    (String::new(), String::new()),
                ],
                Some(Control::PortalAnchor {
                    plane: found.plane.into(),
                    anchor: found.anchor.into(),
                }),
                ready && !named,
                named,
            );
        }
    }

    #[allow(clippy::too_many_lines)] // One block per property of the object.
    fn object_rows(
        &self,
        rows: &mut UiRows,
        fits: &mut Vec<(usize, IdText)>,
        inspected: &inspector::Inspector<'_>,
        summary: &SelectionSummary<'_>,
    ) {
        let SelectionSummary::Object {
            uid,
            prototype,
            plane,
            layer,
            at,
            movable,
            deletable,
        } = summary
        else {
            return;
        };
        let ready = self.blocked.is_none() && self.session.can_edit();
        let mode = self.tools.mode();
        rows.push((format!("Object: {uid}"), None, true, false));
        rows.push((format!("Type: {prototype}"), None, true, false));
        self.object_look_rows((rows, fits), inspected, (uid, prototype), *deletable);
        rows.push((
            format!("Plane: {plane} / Layer: {layer}"),
            None,
            true,
            false,
        ));
        rows.push((position_label(*at), None, true, false));
        if mode == ToolMode::Select {
            self.order_rows(rows, uid, *deletable, ready);
        }
        self.portal_rows(rows, fits, uid, plane);
        rows.push((
            if *deletable {
                "Delete object  Del".into()
            } else {
                "Delete: not allowed for this type".into()
            },
            Some(Control::Delete),
            ready && *deletable,
            false,
        ));
        rows.push((
            "Edit position (x,y)".into(),
            Some(Control::Coordinates),
            ready && *movable,
            false,
        ));
        if mode == ToolMode::Move {
            for (label, delta) in [
                ("Move left", [-1, 0]),
                ("Move right", [1, 0]),
                ("Move up", [0, -1]),
                ("Move down", [0, 1]),
            ] {
                rows.push((
                    label.into(),
                    Some(Control::Nudge(delta)),
                    ready && *movable,
                    false,
                ));
            }
            // Under the rows a still pointer presses again and again: what
            // stands here changes with the tile the object comes to.
            self.order_rows(rows, uid, *deletable, ready);
        }
        for row in &inspected.rows {
            let value = row.current.or(row.from_variant).map_or_else(
                || "<absent>".into(),
                |value| match value {
                    tilewright_source::FieldValue::String(text) => stored_breaks_marked(text),
                    tilewright_source::FieldValue::Json(_) => "Grouped values".into(),
                    _ => inspector::scalar_text(value),
                },
            );
            let supported = true;
            rows.push((
                format!(
                    "{} = {value}{}",
                    row.name,
                    if row.from_variant.is_some() {
                        " (from its look)"
                    } else {
                        ""
                    }
                ),
                Some(Control::Field(row.name.into())),
                ready && row.editable && supported,
                false,
            ));
            let detail = if supported {
                field_description(row)
            } else {
                "Read-only: unsupported text".into()
            };
            rows.push((detail, None, row.editable, false));
            rows.extend(stored_breaks_row(row));
            let choices = tools::field_choices(inspected, row.name);
            if !choices.is_empty() {
                rows.push((
                    format!("Choices: {}", choices.join(", ")),
                    None,
                    true,
                    false,
                ));
            }
        }
        if inspected.truncated {
            rows.push((
                "More fields are unavailable in this view".into(),
                None,
                false,
                false,
            ));
        }
    }

    /// Rows naming a zone id or a terrain palette value are fitted so
    /// the id's distinguishing tail survives a narrow sidebar: they then fit
    /// whole and are not cut at the end again when laid out.
    fn fit_rows(&mut self, rows: &mut UiRows, fits: Fits, width: u32) {
        for (index, text) in fits {
            let Some(row) = rows.get_mut(index) else {
                continue;
            };
            let (height, indent) = match row.1 {
                Some(Control::ZonePalette(_)) => (
                    ZONE_ROW_HEIGHT,
                    crate::workspace_render::thumbnail_indent(ZONE_ROW_HEIGHT),
                ),
                Some(Control::AnchorChoose(_)) => (ZONE_ROW_HEIGHT, 0),
                // Measured as if it had its thumbnail, which it has when
                // its art is ready; without one the row is only wider.
                Some(Control::Palette { .. }) => (
                    PALETTE_ROW_HEIGHT,
                    crate::workspace_render::thumbnail_indent(PALETTE_ROW_HEIGHT),
                ),
                // One variant's row has its picture, when the catalog maps one.
                Some(Control::Look { .. } | Control::ObjectLook { .. })
                    if row_prototype(row.1.as_ref()).is_some_and(|(proto, variant)| {
                        let catalog = self.session.catalog();
                        let resources = self.session.resources();
                        resources.variant_has_art(catalog, proto, variant)
                    }) =>
                {
                    (
                        PALETTE_ROW_HEIGHT,
                        crate::workspace_render::thumbnail_indent(PALETTE_ROW_HEIGHT),
                    )
                }
                _ => (TEXT_ROW_HEIGHT, 0),
            };
            let available = width.saturating_sub(indent);
            row.0 = match text {
                IdText::Id { id, variants } => crate::workspace_render::fit_id(
                    &mut self.text,
                    &id,
                    &variants,
                    available,
                    height,
                ),
                IdText::Path(path) => {
                    crate::workspace_render::fit_path(&mut self.text, &path, available, height)
                }
            };
        }
    }

    fn sidebar(&mut self, ui: &mut WorkspaceUi) {
        let ready = self.blocked.is_none() && self.session.can_edit();
        let x = ui.sidebar_x();
        let width = ui.sidebar_width();
        let (mut rows, fits) = self.inspector_rows();
        self.fit_rows(&mut rows, fits, width);
        self.load_frame_art(&rows, ui.logical_height());
        let y = self.stack_rows(ui, 56);
        let mut y = self.pinned_rows(ui, y);
        if let Some(snapshot) = self
            .tools
            .draft_snapshot()
            .filter(|_| !self.tools.filter_focused())
        {
            let supported = self.draft_missing_glyphs(&snapshot) == Some(0);
            y = Self::draft_field(
                ui,
                Rect {
                    x,
                    y,
                    width,
                    height: crate::workspace_render::FIELD_ROW_HEIGHT,
                },
            );
            ui.widget(
                Rect {
                    x,
                    y,
                    width,
                    height: 22,
                },
                self.draft_hint(supported, width),
                None,
                supported,
                false,
            );
            y += 26;
            ui.widget(
                Rect {
                    x,
                    y,
                    width: width / 2 - 3,
                    height: 28,
                },
                "Apply",
                Some(Control::ApplyDraft),
                ready && supported,
                false,
            );
            ui.widget(
                Rect {
                    x: x + width / 2 + 3,
                    y,
                    width: width / 2 - 3,
                    height: 28,
                },
                "Discard",
                Some(Control::CancelDraft),
                true,
                false,
            );
            y += 36;
        }
        self.sidebar_rows(ui, rows, y);
    }

    /// How many runs of the draft's display text the font pack cannot draw,
    /// laid out at the field row's text size: what the hint checks, and
    /// what the shared field adds to the toolbar's unsupported-text count
    /// ([`shared_field_unsupported`]). `None` when the text cannot be laid
    /// out.
    fn draft_missing_glyphs(
        &mut self,
        snapshot: &tilewright_editor_ui::text_input::TextInputSnapshot,
    ) -> Option<usize> {
        self.text
            .layout(
                &snapshot.display_text,
                crate::workspace_render::text_size(crate::workspace_render::FIELD_ROW_HEIGHT),
                None,
            )
            .ok()
            .map(|layout| layout.missing_glyphs().len())
    }

    /// The open draft's text field at `bounds`: the row reserved for the
    /// shared text field to draw. Returns the next free row.
    fn draft_field(ui: &mut WorkspaceUi, bounds: Rect) -> u32 {
        ui.shared_editable(bounds);
        bounds.y + bounds.height + 4
    }

    /// The hint under a text draft. A zone draft names the zone it edits,
    /// or the parent a new zone goes under, fitted so the id stays
    /// distinguishable.
    fn draft_hint(&mut self, supported: bool, width: u32) -> String {
        if !supported {
            return "Unsupported text; cannot apply".into();
        }
        if self.tools.sub_layer_draft() {
            return "-32768 to 32767; Enter applies".into();
        }
        if let Some([x, y]) = self.tools.anchor_draft() {
            return format!("New anchor id at ({x}, {y}); Enter applies");
        }
        if let Some(uid) = self.tools.portal_draft() {
            let variants = vec![
                ("Portal of ".into(), ": [plane] layer x y".into()),
                ("Portal of ".into(), String::new()),
            ];
            return crate::workspace_render::fit_id(&mut self.text, uid, &variants, width, 22);
        }
        let (zone, variants) = match self.tools.zone_draft_target() {
            None => return "Ctrl+A selects / Enter applies".into(),
            Some((tools::ZoneDraft::Create, None)) => {
                return "New top-level zone: id, space, name".into();
            }
            Some((tools::ZoneDraft::Name, Some(zone))) => (
                zone.to_owned(),
                vec![
                    ("Name of ".into(), "; empty = none".into()),
                    ("Name of ".into(), String::new()),
                ],
            ),
            Some((_, zone)) => (
                zone.unwrap_or_default().to_owned(),
                vec![
                    ("New zone under ".into(), ": id, name".into()),
                    ("New under ".into(), String::new()),
                ],
            ),
        };
        crate::workspace_render::fit_id(&mut self.text, &zone, &variants, width, 22)
    }

    /// The scrolled sidebar rows from logical `y` down. Text rows are
    /// 26 px and Place and terrain palette rows, which carry their
    /// prototype's thumbnail, are 40 px, each with a 2 px gap; only rows that fit whole,
    /// gap included, are laid out. The scroll offset counts rows and stops where the last
    /// row is visible.
    /// Each sidebar row's swatch and swatch outline: a zone row's tint in
    /// Zone mode, the badge legend's badges and the height legend's end
    /// bands.
    fn row_swatches(&self, rows: &UiRows) -> Vec<RowSwatch> {
        let tints = if self.tools.mode() == ToolMode::Zone {
            self.zone_tints()
        } else {
            std::collections::BTreeMap::new()
        };
        let default_zone = self
            .session
            .world()
            .planes()
            .get(self.session.catalog().view().0)
            .and_then(|plane| plane.default_zone.clone());
        let swatch = |control: &Option<Control>| {
            let zone = match control {
                Some(Control::ZonePalette(ZoneChoice::Zone(zone))) => Some(zone),
                Some(Control::ZonePalette(ZoneChoice::Default)) => default_zone.as_ref(),
                _ => None,
            }?;
            tints.get(zone).map(|tint| zones::swatch_color(*tint))
        };
        // The height legend's rows follow the height toggle row in the order
        // `height_legend` gives them; they are found by that place, never by
        // their text.
        let mut legend = std::collections::BTreeMap::new();
        if self.tools.heights_visible()
            && let Some(toggle) = rows
                .iter()
                .position(|row| row.1 == Some(Control::HeightOverlay))
        {
            for (offset, (_, band)) in self.height_legend().into_iter().enumerate() {
                if let Some(band) = band {
                    legend.insert(toggle + 1 + offset, band);
                }
            }
        }
        rows.iter()
            .enumerate()
            .map(|(index, row)| match row.0.as_str() {
                _ if legend.contains_key(&index) => {
                    (Some(heights::swatch_color(legend[&index])), None)
                }
                movement::MARK_KEY => (
                    Some(crate::workspace_render::FALL_MARK),
                    Some(crate::workspace_render::BLOCKED_MARK),
                ),
                ANCHOR_LEGEND => (
                    Some(crate::workspace_render::ANCHOR_BADGE),
                    Some(crate::workspace_render::PORTAL_BADGE),
                ),
                PORTAL_LEGEND => (
                    Some(crate::workspace_render::PORTAL_BADGE),
                    Some(crate::workspace_render::ANCHOR_BADGE),
                ),
                _ => (swatch(&row.1), None),
            })
            .collect()
    }

    /// Loads, in one call for the frame, the art of every thumbnail the
    /// sidebar can show: the prototype being placed and the palette rows
    /// from the scroll position on, no more than fit at the smallest row
    /// height. Palette thumbnails load as they are shown (ADR 0021).
    fn load_frame_art(&self, rows: &UiRows, height: u32) {
        let (from, shown) = thumbnail_window(self.sidebar_scroll, rows.len(), height);
        let placing = self
            .tools
            .placement_choice()
            .map(|proto| (proto, self.placing_variant()));
        let looks = placing.into_iter().chain(
            rows.iter()
                .skip(from)
                .take(shown)
                .filter_map(|row| row_prototype(row.1.as_ref())),
        );
        loader::ensure_variants(
            self.session.history().document().source(),
            self.session.catalog(),
            self.session.resources(),
            looks,
            PreviewLimits::default(),
        );
    }

    /// Holds a thumbnail's art for this frame and gives its texture.
    fn hold(
        &self,
        art: Option<(tilewright_render_world::TextureRef, loader::Art)>,
    ) -> Option<tilewright_render_world::TextureRef> {
        let (texture, art) = art?;
        self.frame_art
            .borrow_mut()
            .insert(texture.id.0, (texture, art));
        Some(texture)
    }

    fn sidebar_rows(&mut self, ui: &mut WorkspaceUi, rows: UiRows, mut y: u32) {
        let x = ui.sidebar_x();
        let width = ui.sidebar_width();
        let bottom = ui.logical_height();
        let swatches = self.row_swatches(&rows);
        // A row's height depends only on whether the catalog maps art for
        // its prototype, so the layout does not move as art is read.
        let (catalog, resources) = (self.session.catalog(), self.session.resources());
        let rows: Vec<_> = rows
            .into_iter()
            .map(|(text, control, enabled, active)| {
                let art = row_prototype(control.as_ref()).is_some_and(|(proto, variant)| {
                    resources.variant_has_art(catalog, proto, variant)
                });
                (text, control, enabled, active, art)
            })
            .collect();
        let height = |row: &(String, Option<Control>, bool, bool, bool)| {
            if row.4 {
                PALETTE_ROW_HEIGHT
            } else if matches!(
                row.1,
                Some(Control::ZonePalette(_) | Control::AnchorChoose(_))
            ) {
                ZONE_ROW_HEIGHT
            } else {
                TEXT_ROW_HEIGHT
            }
        };
        // The furthest scroll that still fills the panel from the last row up.
        let available = bottom.saturating_sub(y);
        let mut used = 0_u32;
        let mut furthest = rows.len();
        while furthest > 0 {
            let pitch = height(&rows[furthest - 1]) + ROW_GAP;
            if used + pitch > available {
                break;
            }
            used += pitch;
            furthest -= 1;
        }
        self.sidebar_scroll = self.sidebar_scroll.min(furthest);
        for (row, swatch) in rows.into_iter().zip(swatches).skip(self.sidebar_scroll) {
            let row_height = height(&row);
            // Like the furthest scroll, a row needs its gap below it too.
            if y + row_height + ROW_GAP > bottom {
                break;
            }
            let thumbnail = row_prototype(row.1.as_ref()).and_then(|(proto, variant)| {
                self.hold(resources.variant_texture(catalog, proto, variant))
            });
            let (text, control, enabled, active, _) = row;
            let before = ui.widgets.len();
            ui.widget(
                Rect {
                    x,
                    y,
                    width,
                    height: row_height,
                },
                text,
                control,
                enabled,
                active,
            );
            if ui.widgets.len() > before
                && let Some(widget) = ui.widgets.last_mut()
            {
                widget.thumbnail = thumbnail;
                (widget.swatch, widget.swatch_outline) = swatch;
            }
            y += row_height + ROW_GAP;
        }
    }

    /// The Place palette filter, fixed at the top of the sidebar above the
    /// scrolled rows: the focused text field with a hint, or a plain row
    /// showing the filter that focuses it. Returns the next free row.
    fn filter_field(&self, ui: &mut WorkspaceUi, mut y: u32) -> u32 {
        let x = ui.sidebar_x();
        let width = ui.sidebar_width();
        if self.tools.draft_snapshot().is_some() && self.tools.filter_focused() {
            // The row reserved for the shared field to draw.
            y = Self::draft_field(
                ui,
                Rect {
                    x,
                    y,
                    width,
                    height: crate::workspace_render::FIELD_ROW_HEIGHT,
                },
            );
            ui.widget(
                Rect {
                    x,
                    y,
                    width,
                    height: 22,
                },
                FILTER_HINT,
                None,
                true,
                false,
            );
            return y + 26;
        }
        let filter = self.tools.palette_filter();
        ui.widget(
            Rect {
                x,
                y,
                width,
                height: 30,
            },
            if filter.is_empty() {
                FILTER_PLACEHOLDER.into()
            } else {
                format!("Filter: {filter}")
            },
            Some(Control::PaletteFilter),
            true,
            !filter.is_empty(),
        );
        y + 34
    }

    /// The pinned, unclickable row under the filter that always names the
    /// prototype a tile click places, in full and with its thumbnail, even
    /// when the filter hides its palette row. It never scrolls, and is
    /// dimmed while a blocked session refuses placing. Returns the next free
    /// row.
    /// The mode's rows above the scrolled rows: Place's filter and choice,
    /// Terrain's rule, Sculpt's tool. Returns the next free row.
    fn pinned_rows(&mut self, ui: &mut WorkspaceUi, mut y: u32) -> u32 {
        match self.tools.mode() {
            ToolMode::Place if !tools::object_palette(self.session.catalog()).is_empty() => {
                y = self.filter_field(ui, y);
                y = self.placing_row(ui, y);
                y = self.stamp_turn_row(ui, y);
                self.capture_row(ui, y)
            }
            ToolMode::Terrain => self.rule_row(ui, y),
            ToolMode::Sculpt => self.sculpt_tool_row(ui, y),
            _ => y,
        }
    }

    /// Terrain mode's current rule, above the scrolled rows so it is always
    /// on screen; pressing it moves to the next rule, as F does.
    fn rule_row(&self, ui: &mut WorkspaceUi, y: u32) -> u32 {
        let rule = self.tools.terrain_rule();
        let name = match rule {
            TerrainRule::Brush => "Brush",
            TerrainRule::Fill => "Fill",
            TerrainRule::Replace => "Replace",
            TerrainRule::Road => "Road",
        };
        ui.widget(
            Rect {
                x: ui.sidebar_x(),
                y,
                width: ui.sidebar_width(),
                height: TEXT_ROW_HEIGHT,
            },
            format!("Rule: {name}  F"),
            Some(Control::TerrainRule(rule.next())),
            true,
            false,
        );
        y + TEXT_ROW_HEIGHT + ROW_GAP
    }

    /// Sculpt mode's tool and step, above the scrolled rows so they are
    /// always on screen; pressing it moves to the next tool, as F does.
    fn sculpt_tool_row(&self, ui: &mut WorkspaceUi, y: u32) -> u32 {
        let tool = self.tools.sculpt_tool();
        ui.widget(
            Rect {
                x: ui.sidebar_x(),
                y,
                width: ui.sidebar_width(),
                height: TEXT_ROW_HEIGHT,
            },
            match (tool, self.sculpt_preview().map(|preview| preview.goal)) {
                // The target exists once a stroke has sampled it.
                (SculptTool::Flatten, Some(SculptGoal::Target(target))) => {
                    format!("Sculpt: Flatten to {target}  F")
                }
                (SculptTool::Flatten, _) => "Sculpt: Flatten  F".to_owned(),
                (SculptTool::Smooth, _) => "Sculpt: Smooth  F".to_owned(),
                (SculptTool::Ramp, _) => "Sculpt: Ramp  F".to_owned(),
                (SculptTool::Cliff, _) => "Sculpt: Cliff  F".to_owned(),
                _ => format!(
                    "Sculpt: {} by {}  F",
                    if tool == SculptTool::Lower {
                        "Lower"
                    } else {
                        "Raise"
                    },
                    self.tools.sculpt_step()
                ),
            },
            Some(Control::SculptTool(tool.next())),
            true,
            // Always on screen, so it carries the active style even when
            // the "Sculpt heights" row has scrolled away.
            true,
        );
        y + TEXT_ROW_HEIGHT + ROW_GAP
    }

    fn placing_row(&self, ui: &mut WorkspaceUi, y: u32) -> u32 {
        let catalog = self.session.catalog();
        let (text, thumbnail) = match (self.tools.stamp_choice(), self.tools.placement_choice()) {
            // Erasing places nothing: no thumbnail.
            _ if self.tools.erasing_objects() => (self.area_erase_pinned(), None),
            // Nor has a scatter one.
            _ if self.scattering() => (self.scatter_pinned(), None),
            // A copy, like a stamp, has no one thumbnail.
            _ if self.tools.copy_choice().is_some() => {
                (self.copy_label().unwrap_or_default(), None)
            }
            // A stamp has no one thumbnail: its row names it and its count.
            (Some(name), _) => {
                let count = catalog
                    .editing()
                    .stamps
                    .get(name)
                    .map_or(0, |stamp| stamp.objects.len());
                (format!("Stamping {}: {name}", objects_words(count)), None)
            }
            (None, Some(proto)) => (
                format!("Placing: {proto}"),
                self.hold(self.session.resources().variant_texture(
                    catalog,
                    proto,
                    self.placing_variant(),
                )),
            ),
            (None, None) => ("Placing: choose a type below".into(), None),
        };
        // While erasing or scattering, the row keeps the height it has for
        // the chosen prototype, so choosing or leaving either never moves
        // the rows below it under the pointer.
        let has_art = self
            .tools
            .placement_choice()
            .is_some_and(|proto| self.session.resources().prototype_has_art(catalog, proto));
        let brushed = self.tools.erasing_objects() || self.scattering();
        let keeps_height = brushed && has_art;
        let placing =
            self.tools.stamp_choice().is_none() && self.tools.copy_choice().is_none() && !brushed;
        let height = if (placing && has_art) || keeps_height {
            PALETTE_ROW_HEIGHT
        } else {
            TEXT_ROW_HEIGHT
        };
        let before = ui.widgets.len();
        ui.widget(
            Rect {
                x: ui.sidebar_x(),
                y,
                width: ui.sidebar_width(),
                height,
            },
            text,
            None,
            self.session.status().phase != SessionPhase::Blocked,
            false,
        );
        if ui.widgets.len() > before
            && let Some(widget) = ui.widgets.last_mut()
        {
            widget.thumbnail = thumbnail;
        }
        y + height + ROW_GAP
    }

    /// With a stamp chosen, under the placing row: its turn and its mirror,
    /// each a button that does what its key does (R, M) and shows the
    /// current state, always on screen. Like the keys they never touch the
    /// World, so they stay enabled while editing is paused. Returns the
    /// next free row.
    fn stamp_turn_row(&mut self, ui: &mut WorkspaceUi, y: u32) -> u32 {
        let y = self.look_row(ui, y);
        if let Some(facing) = self.tools.facing_choice(self.session.catalog()) {
            return self.facing_row(ui, y, facing);
        }
        if !self.tools.stamp_chosen() {
            return y;
        }
        let (degrees, mirrored) = self.tools.stamp_turn().shown(self.stamp_view());
        // Like R and M, inert in a blocked session, where nothing can be
        // placed.
        let enabled = self.session.status().phase != SessionPhase::Blocked;
        let x = ui.sidebar_x();
        let half = ui.sidebar_width().saturating_sub(ROW_GAP) / 2;
        ui.widget(
            Rect {
                x,
                y,
                width: half,
                height: TEXT_ROW_HEIGHT,
            },
            format!("Turn: {degrees}\u{b0}  R"),
            Some(Control::StampTurn),
            enabled,
            degrees != 0,
        );
        ui.widget(
            Rect {
                x: x + half + ROW_GAP,
                y,
                width: half,
                height: TEXT_ROW_HEIGHT,
            },
            if mirrored {
                "Mirror: on  M"
            } else {
                "Mirror: off  M"
            },
            Some(Control::StampMirror),
            enabled,
            mirrored,
        );
        y + TEXT_ROW_HEIGHT + ROW_GAP
    }

    /// With a prototype with a catalog `facing` chosen (ADR 0022), under
    /// the placing row: the facing the next placement gets, a button that
    /// turns it as R does. Like R it never touches the World, so it stays
    /// enabled while editing is paused; inert in a blocked session, where
    /// R is Reopen. Returns the next free row.
    fn facing_row(&self, ui: &mut WorkspaceUi, y: u32, facing: &str) -> u32 {
        let enabled = self.session.status().phase != SessionPhase::Blocked;
        ui.widget(
            Rect {
                x: ui.sidebar_x(),
                y,
                width: ui.sidebar_width(),
                height: TEXT_ROW_HEIGHT,
            },
            match self.seen_facing(facing) {
                _ if self.tools.facing_from_look(self.session.catalog()) => {
                    "Facing: from its look  R".into()
                }
                Some(seen) => format!("Facing: {facing} (seen as {seen})  R"),
                None => format!("Facing: {facing}  R"),
            },
            Some(Control::FacingTurn),
            enabled,
            false,
        );
        y + TEXT_ROW_HEIGHT + ROW_GAP
    }

    /// How the turned view shows a placement facing `facing`, when that
    /// differs from `facing` (ADR 0022).
    fn seen_facing(&self, facing: &str) -> Option<String> {
        let member = self
            .tools
            .placement_choice()
            .and_then(|proto| self.session.catalog().facing(proto))?;
        let seen = member.shown(facing, self.view.rotation);
        (seen != facing).then(|| seen.to_owned())
    }

    /// The status panel under the World view: the status line, then the
    /// details (refusals, the blocked state, and the notes and warnings of
    /// the change just saved).
    fn status_panel(&mut self, ui: &mut WorkspaceUi) {
        let logical = ui.logical_size();
        let y = ui.details_y();
        // A persistent, quiet indication while project art is loaded, so a
        // person taking a screenshot knows; evidence frames are also marked.
        if self.session.catalog().contains_project_art() {
            ui.widget(
                Rect {
                    x: 226,
                    y: y + 6,
                    width: logical.0.saturating_sub(320.min(logical.0 / 2) + 20 + 216),
                    height: 28,
                },
                PROJECT_ART_LABEL,
                None,
                true,
                false,
            );
        }
        let width = logical.0.saturating_sub(320.min(logical.0 / 2) + 20);
        let status = self.status_label();
        let status = self.fit_place_status(status, width, 22);
        ui.widget(
            Rect {
                x: 10,
                y: y + 38,
                width,
                height: 22,
            },
            status,
            None,
            true,
            false,
        );
        let details = self.details_lines(logical.0.saturating_sub(320.min(logical.0 / 2) + 20));
        let lines = usize::try_from(logical.1.saturating_sub(y + 64) / 20).unwrap_or(0);
        self.details_scroll = self.details_scroll.min(details.len().saturating_sub(lines));
        for (index, line) in details
            .into_iter()
            .skip(self.details_scroll)
            .take(lines)
            .enumerate()
        {
            ui.widget(
                Rect {
                    x: 10,
                    y: y + 64 + u32::try_from(index).unwrap_or(0) * 20,
                    width: logical.0.saturating_sub(320.min(logical.0 / 2) + 20),
                    height: 20,
                },
                line,
                None,
                true,
                false,
            );
        }
    }

    /// What an open portal step asks for, naming the object.
    fn portal_status(&self) -> Option<String> {
        let (uid, step) = self.tools.portal_step()?;
        (self.session.status().phase == SessionPhase::Ready).then(|| match step {
            PortalStep::PickTile => format!(
                "Click a tile in the view: the portal of {} leads there.",
                anchors::short(uid)
            ),
            PortalStep::Anchors => format!(
                "Choose an anchor in the sidebar for the portal of {}.",
                anchors::short(uid)
            ),
        })
    }

    /// The status line's words when the filter hides the chosen `proto`.
    fn filtered_out(&self, proto: &str) -> &'static str {
        let shown = self.tools.filtered_palette(self.session.catalog());
        if shown.contains(&proto) {
            ""
        } else {
            " (hidden by the filter)"
        }
    }

    /// The variant the next placement always has, when it has one.
    fn placing_variant(&self) -> Option<&str> {
        match self.tools.look_choice(self.session.world())? {
            Some(VariantChoice::Variant(variant)) => Some(variant),
            _ => None,
        }
    }

    #[allow(clippy::too_many_lines)]
    fn status_label(&self) -> String {
        if self.session.status().phase == SessionPhase::Blocked {
            return "Editing blocked. Recovery details below.".into();
        }
        if let Some(blocked) = &self.blocked {
            return blocked.status().into();
        }
        if let Some(preview) = self.sculpt_preview() {
            return format!(
                "{}{}{}",
                preview.status(),
                if self
                    .tools
                    .stroke()
                    .is_some_and(tilewright_editor_ui::brush::Stroke::capped)
                {
                    " Brush limit reached."
                } else {
                    ""
                },
                // The marks need no cell slots.
                if preview.plan.is_ok() && self.preview_omitted {
                    " Too many cells to preview."
                } else {
                    ""
                }
            );
        }
        if let Some(preview) = self.line_preview() {
            return format!(
                "{}{}",
                preview.status(),
                if preview.plan.is_ok() && self.preview_omitted {
                    " Too many cells to preview."
                } else {
                    ""
                }
            );
        }
        if let Some(status) = self.area_erase_status().or_else(|| self.scatter_status()) {
            return status;
        }
        if let Some(stroke) = self.tools.stroke() {
            let changes = self.stroke_plan(stroke).map_or(0, |cells| cells.len());
            let world = self.session.world();
            let target = match stroke.target() {
                StrokeTarget::Terrain(proto) => {
                    terrain_words(world, stroke.grid(), proto.as_deref())
                }
                StrokeTarget::Zone(Some(zone)) => format!("into zone {zone}"),
                StrokeTarget::Zone(None) => "back to the default zone".into(),
                StrokeTarget::Scatter { palette, seed } => {
                    format!("from palette {palette} (seed {seed})")
                }
                // Said by `sculpt_preview` above.
                StrokeTarget::Heights { amount } => format!("by {amount}"),
                StrokeTarget::Flatten { target } => format!("to {target}"),
                StrokeTarget::Smooth { .. } => "smooth".into(),
            };
            // An erase says so first: "Erasing 9 cells", "Clearing
            // overrides on 9 cells".
            let by = by_terrain_words(stroke.by_terrain());
            let head = match stroke.target() {
                StrokeTarget::Terrain(None)
                    if tools::is_transition_output(world, stroke.grid()) =>
                {
                    format!("Clearing overrides on {} cells{by}", stroke.len())
                }
                StrokeTarget::Terrain(None) => format!("Erasing {} cells{by}", stroke.len()),
                _ => format!("Painting {} cells {target}{by}", stroke.len()),
            };
            return format!(
                "{head}, {changes} to change; release to apply.{}{}",
                if stroke.capped() {
                    " Brush limit reached."
                } else {
                    ""
                },
                if self.preview_omitted {
                    " Too many cells to preview.".to_owned()
                } else if self.prepared.cell_slots().is_none() {
                    " Preview unavailable for this view.".to_owned()
                } else {
                    self.transition_words()
                }
            );
        }
        // A refused input's notice is newer than any view word: a zoom or
        // pan clears the notice when it sets one.
        if self.notice.is_some() {
            return "Input not applied. Details below.".into();
        }
        match &self.view_note {
            Some(ViewNote::Refused { status, .. } | ViewNote::RoadDropped(status)) => {
                return (*status).into();
            }
            // Below the road's and the copy's own status lines, which say
            // more about what holds the view.
            Some(ViewNote::Held(status)) => {
                return self
                    .road_status()
                    .or_else(|| self.capture_status())
                    .unwrap_or_else(|| (*status).into());
            }
            Some(ViewNote::Resumed) => return VIEW_RESUMED.into(),
            Some(
                ViewNote::Layer(status) | ViewNote::Turned(status) | ViewNote::Playback(status),
            ) => return status.clone(),
            None => {}
        }
        if !self.session.catalog().editable() {
            return VIEW_ONLY_STATUS.into();
        }
        if let Some(status) = self.road_status() {
            return status;
        }
        if let Some(status) = self.fill_status() {
            return status;
        }
        if let Some(status) = self.capture_status() {
            return status;
        }
        if let Some(status) = self.place_status() {
            return status;
        }
        if let Some(status) = self.stamp_status() {
            return status;
        }
        if self.preview_omitted {
            // Badges show with the zones, and alone in Anchor mode.
            return match (self.tools.heights_visible(), self.tools.zones_visible()) {
                (true, true) => {
                    "Height tint, zone overlay and badges left out: too many cells for one frame."
                }
                (true, false) if self.tools.badges_visible() => {
                    "Height tint and badges left out: too many cells for one frame."
                }
                (true, false) => "Height tint left out: too many cells for one frame.",
                (false, true) => "Zone overlay and badges left out: too many cells for one frame.",
                (false, false) => "Anchor and portal badges left out: too many for one frame.",
            }
            .into();
        }
        if self.overlay_unavailable() && self.tools.mode() == ToolMode::Sculpt {
            // Sculpt marks need no cell slots: only the tints are missing.
            return match (self.tools.heights_visible(), self.tools.zones_visible()) {
                (true, true) => "Height tint and zone overlay unavailable for this view.",
                (true, false) => HEIGHTS_UNAVAILABLE,
                _ => "Zone overlay unavailable for this view.",
            }
            .into();
        }
        if self.overlay_unavailable() {
            let others = self.tools.zones_visible()
                || self.tools.stroking()
                || self.fill_changes().is_some()
                || self.stamp_preview().is_some()
                || self.capture_dragging();
            return match (self.tools.heights_visible(), others) {
                (true, true) => HEIGHTS_AND_OVERLAY_UNAVAILABLE,
                (true, false) => HEIGHTS_UNAVAILABLE,
                _ => OVERLAY_UNAVAILABLE,
            }
            .into();
        }
        if let Some(status) = self.portal_status() {
            return status;
        }
        match self.session.status().phase {
            SessionPhase::Ready if self.session.status().applied == Some(true) => {
                let status = saved_status(self.session.notes(), self.undone);
                return if self.layers.changed {
                    status + layers_view::HIDDEN_CHANGED
                } else {
                    status
                };
            }
            // Terrain mode on a hidden grid: a stroke or click would be
            // refused, so this comes before its previews.
            SessionPhase::Ready if self.terrain_hidden_status().is_some() => {
                return self.terrain_hidden_status().unwrap_or_default();
            }
            SessionPhase::Ready if self.tools.erasing_objects() && self.area_erase_ready().is_some() => {
                return self.area_erase_ready().unwrap_or_default();
            }
            SessionPhase::Ready if self.scatter_ready().is_some() => {
                return self.scatter_ready().unwrap_or_default();
            }
            SessionPhase::Ready if self.stamping() => {
                let name = self.stamp_name().unwrap_or_default();
                // A member on a hidden layer: the click would be refused.
                if let Some(layer) = self.stamp_hidden() {
                    return format!(
                        "Layer {layer} is hidden: show it in the Layers list to stamp {name}."
                    );
                }
                let left_out = match self.tools.copy_choice().map(tilewright_editor_ui::capture::CapturedCopy::hidden) {
                    None | Some(0) => String::new(),
                    Some(count) => format!(" {}", capture_view::hidden_left_out(count)),
                };
                return format!(
                    "Ready. Click a tile to stamp {name} ({}); R turns, M mirrors{}.{left_out}",
                    objects_words(self.stamp_count()),
                    if self.tools.copy_choice().is_some() {
                        ", Esc drops it"
                    } else {
                        ""
                    }
                );
            }
            SessionPhase::Ready if self.tools.mode() == ToolMode::Place => {
                return self.tools.placement_choice().map_or_else(
                    || "Choose a type to place in the sidebar.".into(),
                    |proto| {
                        if let Some(layer) = self.placement_hidden(proto) {
                            format!(
                                "Layer {layer} is hidden: show it in the Layers list to place {proto}."
                            )
                        } else {
                            let catalog = self.session.catalog();
                            let facing = match self.tools.facing_choice(catalog) {
                                None => String::new(),
                                Some(_) if self.tools.facing_from_look(catalog) => {
                                    ", facing as its look says (R turns it)".into()
                                }
                                Some(value) => format!(" facing {value} (R turns it)"),
                            };
                            let filtered = self.filtered_out(proto);
                            format!("Ready. Click a tile to place {proto}{facing}{filtered}.")
                        }
                    },
                );
            }
            SessionPhase::Ready if self.tools.mode() == ToolMode::Zone => {
                let editing = self.session.catalog().editing();
                if !editing.zones.paint && editing.zones.manage {
                    return "Showing zones. Choose a zone in the sidebar to manage it.".into();
                }
                if !editing.zones.paint {
                    return "Showing zones. This catalog does not grant zone painting.".into();
                }
                return match self.tools.zone_choice() {
                    None => "Showing zones. Choose a zone in the sidebar to paint.".into(),
                    Some(ZoneChoice::Zone(zone)) => format!("Ready. Drag to paint zone {zone}."),
                    Some(ZoneChoice::Default) => {
                        "Ready. Drag to return tiles to the default zone.".into()
                    }
                };
            }
            SessionPhase::Ready if self.tools.mode() == ToolMode::Anchor => {
                if !self.session.catalog().editing().anchors.edit {
                    return "Showing anchors. This catalog does not grant anchor editing.".into();
                }
                return match self.tools.anchor_choice() {
                    None => "Showing anchors. Select a tile for a new anchor, or choose one below."
                        .into(),
                    Some(anchor) => format!(
                        "Anchor {} chosen. Select a tile to move it there, or delete it.",
                        anchors::short(anchor)
                    ),
                };
            }
            SessionPhase::Ready
                if self.tools.mode() == ToolMode::Sculpt
                    && self.tools.sculpt_tool() == SculptTool::Flatten =>
            {
                "Ready. Drag to flatten heights to the start tile's height."
            }
            SessionPhase::Ready
                if self.tools.mode() == ToolMode::Sculpt
                    && self.tools.sculpt_tool() == SculptTool::Smooth =>
            {
                "Ready. Drag to smooth heights toward their neighbours."
            }
            SessionPhase::Ready
                if self.tools.mode() == ToolMode::Sculpt
                    && self.tools.sculpt_tool() == SculptTool::Ramp =>
            {
                "Ready. Drag from where the ramp starts to where it ends."
            }
            SessionPhase::Ready if self.cliff_chosen() => {
                return format!(
                    "Ready. Drag along the cliff's top edge; it drops to the ground just across it on the {} (I switches).",
                    side_words(self.tools.cliff_drop())
                );
            }
            SessionPhase::Ready if self.tools.drawing_road() => {
                "Ready. Click tiles to draw a road; Enter builds it."
            }
            SessionPhase::Ready if self.tools.mode() == ToolMode::Sculpt => {
                return format!(
                    "Ready. Drag to {} heights by {}.",
                    self.tools.sculpt_tool().as_str(),
                    self.tools.sculpt_step()
                );
            }
            SessionPhase::Ready => "Ready. Select an object or choose Terrain.",
            SessionPhase::Retaining => "Saving recovery information...",
            SessionPhase::Publishing => "Saving changes...",
            SessionPhase::Blocked => "Editing blocked. Recovery details below.",
        }
        .into()
    }

    fn details_lines(&mut self, width: u32) -> Vec<String> {
        let mut details = Vec::new();
        if let Some(reason) = &self.blocked {
            details.push(format!("Rendering blocked: {reason}"));
            details.push(reason.remedy().into());
        }
        if let Some(ViewNote::Refused { reason, .. }) = &self.view_note {
            details.push(format!("The view stays where it was: {reason}"));
        }
        if let Some(reason) = &self.notice {
            details.push(reason.clone());
        }
        // While layers are hidden the details always say so.
        if !self.view.hidden_layers.is_empty() {
            details.push(self.hidden_line());
        }
        // The status line may cut a refusal of the running sculpt stroke;
        // the details give it whole.
        if let Some(SculptPreview {
            plan: Err(reason), ..
        }) = self.sculpt_preview()
        {
            details.push(format!("Release prepares nothing: {reason}"));
        }
        if let Some(Err(reason)) = self.scatter_preview().as_ref().map(|preview| &preview.plan) {
            details.push(format!("Release places nothing: {reason}"));
        }
        if let Some(RoadPreview {
            changes: Err(reason),
            ..
        }) = self.road_preview()
        {
            details.push(format!("Enter prepares nothing: {reason}"));
        }
        let status = self.session.status();
        if status.phase == SessionPhase::Blocked {
            details.push(format!("Reason: {}", status.message));
            for (label, value) in [
                ("Source changed", status.applied),
                ("Durable on disk", status.durable),
                ("Cleanup finished", status.cleaned),
            ] {
                details.push(format!(
                    "{label}: {}",
                    value.map_or("not reported", |value| if value { "yes" } else { "no" })
                ));
            }
            if let Some(record) = &status.recovery_descriptor {
                details.push(format!("Recovery record: {record}"));
            }
            details.push("Keep the recovery record. Inspect source before reopening.".into());
        }
        // The notes and warnings of the change just saved, whole; a later
        // refusal's notice replaces them, so they are never read as its.
        if self.session.status().phase == SessionPhase::Ready
            && self.session.status().applied == Some(true)
            && self.notice.is_none()
        {
            details.extend(self.session.notes().iter().cloned());
        }
        details
            .into_iter()
            .flat_map(|line| crate::workspace_render::wrap_text(&mut self.text, &line, width, 20))
            .collect()
    }

    /// Make the brush scatter catalog palette `name`, sampling its grid.
    fn choose_scatter_palette(&mut self, name: &str) -> Result<()> {
        self.tools
            .choose_scatter(self.session.catalog(), name)
            .map_err(|error| error.to_string())?;
        // A road drawn with a terrain keeps its points and gets its one
        // seed now.
        self.seed_road()?;
        let grid = self.session.catalog().editing().palettes[name].grid.clone();
        if self.view.grid.as_deref() != Some(grid.as_str()) {
            self.view.grid = Some(grid);
            self.action(Action::ClearSelection)?;
        }
        Ok(())
    }

    /// A sidebar, toolbar or key control. While a road is drawn only the
    /// controls [`road_allows`] names apply; every other one (each that
    /// prepares an edit, opens a draft or a pick step) is refused. One that
    /// ends the road (a mode, a rule, a terrain or palette of another grid)
    /// says so on the status line.
    fn control(&mut self, control: Control) -> Result<()> {
        self.presented_generation = None;
        self.notice = None;
        self.view_note = None;
        let road = self.tools.road().is_some();
        if road && !road_allows(&control) {
            return Err(ROAD_IN_PROGRESS.into());
        }
        let (mode, rule) = (self.tools.mode(), self.tools.terrain_rule());
        let result = self.apply_control(control);
        if road && self.tools.road().is_none() {
            self.view_note = Some(ViewNote::RoadDropped(if self.tools.mode() != mode {
                ROAD_ENDED_BY_MODE
            } else if self.tools.terrain_rule() != rule {
                ROAD_ENDED_BY_RULE
            } else {
                ROAD_ENDED_BY_GRID
            }));
        }
        result
    }

    #[allow(clippy::too_many_lines)] // One arm per control.
    fn apply_control(&mut self, control: Control) -> Result<()> {
        match control {
            Control::Select
            | Control::Move
            | Control::Terrain
            | Control::Zone
            | Control::Anchor
            | Control::Place
            | Control::Sculpt
            | Control::SculptTool(_)
            | Control::SculptStep(_) => self.mode_control(&control),
            Control::HeightOverlay => {
                self.tools.toggle_heights();
                Ok(())
            }
            Control::LayerList => {
                self.layers.listed = !self.layers.listed;
                Ok(())
            }
            Control::LayerVisibility(name) => self.toggle_layer(&name),
            Control::StackEntry(key) => self.select_listed(key),
            Control::Order(to) => self.reorder_selected(to),
            Control::TurnView
            | Control::AnimationPlay
            | Control::AnimationStep
            | Control::AnimationScrub => self.playback_control(&control, Instant::now()),
            Control::FacingTurn => self.turn_facing(),
            Control::LookNext
            | Control::Look { .. }
            | Control::ObjectLooks
            | Control::ObjectLook { .. } => self.look_control(control),
            Control::KeepWalkable => self.toggle_keep_walkable(),
            Control::CliffSide => {
                if !self.cliff_chosen() {
                    return Err("The low side is for Sculpt mode's Cliff tool.".into());
                }
                self.tools.toggle_cliff_drop();
                Ok(())
            }
            Control::MatchTerrain => self.toggle_match_terrain(),
            Control::ZoneOverlay
            | Control::ZonePalette(_)
            | Control::ZoneName
            | Control::ZoneParents
            | Control::ZoneParent(_)
            | Control::ZoneCreate(_)
            | Control::ZoneDelete => self.zone_control(control),
            // Enter in the focused filter keeps its text and releases focus;
            // the filter is never applied.
            Control::ApplyDraft if self.tools.filter_focused() => {
                self.tools.release_filter();
                Ok(())
            }
            Control::ApplyDraft => self.apply_draft(),
            Control::AnchorChoose(_)
            | Control::AnchorCreate
            | Control::AnchorMove
            | Control::AnchorDelete => self.anchor_control(control),
            Control::PortalAnchors
            | Control::PortalAnchor { .. }
            | Control::PortalPick
            | Control::PortalLocation
            | Control::PortalClear => self.portal_control(control),
            Control::PaletteFilter => self.tools.focus_filter().map_err(|error| error.to_string()),
            Control::PlacePalette(prototype) => self
                .tools
                .choose_placement(self.session.catalog(), &prototype)
                .map_err(|error| error.to_string()),
            Control::StampPalette(_)
            | Control::StampTurn
            | Control::StampMirror
            | Control::EraseObjects => self.stamp_control(&control),
            Control::ScatterObjects(_)
            | Control::ScatterDensity(_)
            | Control::ScatterDistance(_) => self.scatter_control(&control),
            Control::CopyArea | Control::DropCopy => self.capture_control(&control),
            Control::Clear => self.action(Action::ClearSelection),
            Control::Delete => self.delete_selected(),
            Control::Undo => self.action(Action::Undo),
            Control::Redo => self.action(Action::Redo),
            Control::Nudge(delta) => self.nudge(delta),
            Control::BrushSize(_) | Control::BrushShape => self.brush_control(&control),
            Control::TerrainRule(rule) => {
                self.tools.set_terrain_rule(rule);
                self.forget_hover();
                Ok(())
            }
            Control::GradeRoad(grade) => self.grade_road(grade),
            Control::ScatterPalette(name) => self.choose_scatter_palette(&name),
            Control::RoadStyle(name) => self.choose_road_style(&name),
            Control::FavouriteStar => self.favourite_control(&favourites_view::Change::Star),
            Control::FavouriteRaise => self.favourite_control(&favourites_view::Change::Raise),
            Control::FavouriteRemove(favourite) => {
                self.favourite_control(&favourites_view::Change::Remove(favourite))
            }
            Control::Palette { grid, prototype } => {
                self.tools
                    .choose_terrain(self.session.catalog(), &grid, &prototype)
                    .map_err(|error| error.to_string())?;
                self.view_terrain_grid(grid)
            }
            Control::ErasePalette(grid) => {
                self.tools
                    .choose_erase(self.session.catalog(), &grid)
                    .map_err(|error| error.to_string())?;
                self.view_terrain_grid(grid)
            }
            Control::EditDraft => Ok(()),
            Control::CancelDraft => {
                self.tools.cancel();
                Ok(())
            }
            Control::Coordinates | Control::Field(_) | Control::SubLayer => {
                self.draft_control(control)
            }
        }
    }

    /// `[`, `]` and B, and their rows: resize or reshape the brush. Refused
    /// while a road style is chosen, which draws its own width.
    fn brush_control(&mut self, control: &Control) -> Result<()> {
        if let Some(reason) = self.brush_held_by_style() {
            return Err(reason);
        }
        let brush = self.tools.brush();
        self.tools.set_brush(match control {
            Control::BrushSize(delta) => brush.resized(i32::from(*delta)),
            _ => brush.toggled_shape(),
        });
        Ok(())
    }

    /// After a terrain value or Empty row of `grid` is chosen: Terrain
    /// mode picks cells of that grid's mask, so another grid clears the
    /// selection.
    fn view_terrain_grid(&mut self, grid: String) -> Result<()> {
        if self.view.grid.as_deref() != Some(grid.as_str()) {
            self.view.grid = Some(grid);
            self.action(Action::ClearSelection)?;
        }
        Ok(())
    }

    /// Apply the open draft (Enter, Apply, or a press elsewhere): its
    /// action is dispatched, and saved at once. A draft that was not edited
    /// just closes. A draft whose action is refused, by the tools or by the
    /// session, stays open with its text, stamped again for the rebuilt
    /// frame; one whose change was published closes, even when the rebuild
    /// after it failed.
    fn apply_draft(&mut self) -> Result<()> {
        if !self.tools.draft_edited() {
            self.tools.cancel();
            return Ok(());
        }
        let kept = self.tools.keep_draft();
        let action = if self.tools.zone_draft().is_some() {
            self.zone_draft_action()
        } else if self.tools.anchor_draft().is_some() {
            self.anchor_draft_action()
        } else if self.tools.portal_draft().is_some() {
            self.portal_draft_action()
        } else {
            self.field_draft_action()
        }?;
        let depths = self.session.history().depths();
        let result = self.action(action);
        if result.is_err()
            && self.session.history().depths() == depths
            && let Some(kept) = kept
        {
            let inspected = inspector::inspect(
                self.session.world(),
                self.session.catalog(),
                self.session.selection(),
                self.session.generation(),
                self.session.history().document().revision(),
            );
            self.tools.reopen_draft(kept, &inspected);
            self.presented_generation = None;
        }
        result
    }

    /// Place mode's stamp controls: choose a stamp, turn it, mirror it;
    /// and its Erase objects row, chosen in place of a stamp or prototype.
    /// Turning and mirroring are inert in a blocked session, like R and M.
    fn stamp_control(&mut self, control: &Control) -> Result<()> {
        if matches!(control, Control::StampTurn | Control::StampMirror)
            && self.session.status().phase == SessionPhase::Blocked
        {
            return Err(STAMP_BLOCKED.into());
        }
        match control {
            Control::StampPalette(name) => self
                .tools
                .choose_stamp(self.session.catalog(), name)
                .map_err(|error| error.to_string()),
            // Erase objects is a choice among the stamps and prototypes.
            Control::EraseObjects => self
                .tools
                .choose_erase_objects(self.session.catalog())
                .map_err(|error| error.to_string()),
            Control::StampTurn => self.tools.turn_stamp().map_err(|error| error.to_string()),
            _ => self
                .tools
                .mirror_stamp(self.stamp_view())
                .map_err(|error| error.to_string()),
        }
    }

    /// The modes, and Sculpt mode's tool and step.
    fn mode_control(&mut self, control: &Control) -> Result<()> {
        let mode = match control {
            Control::SculptTool(tool) => {
                self.tools.set_sculpt_tool(*tool);
                return Ok(());
            }
            Control::SculptStep(step) => {
                return self
                    .tools
                    .set_sculpt_step(*step)
                    .map_err(|error| error.to_string());
            }
            Control::Place => {
                self.forget_hover();
                return self.enter_place_mode();
            }
            Control::Sculpt => {
                self.forget_hover();
                return self.enter_sculpt_mode();
            }
            Control::Move => ToolMode::Move,
            Control::Terrain => ToolMode::Terrain,
            Control::Zone => ToolMode::Zone,
            Control::Anchor => ToolMode::Anchor,
            _ => ToolMode::Select,
        };
        self.tools.set_mode(mode);
        self.forget_hover();
        self.sidebar_scroll = 0;
        Ok(())
    }

    /// The coordinate and field drafts: begin one.
    fn draft_control(&mut self, control: Control) -> Result<()> {
        let inspected = inspector::inspect(
            self.session.world(),
            self.session.catalog(),
            self.session.selection(),
            self.session.generation(),
            self.session.history().document().revision(),
        );
        match control {
            Control::Coordinates => {
                let unavailable = self.edit_unavailable()?;
                self.tools
                    .begin_move(&inspected, unavailable)
                    .map_err(|error| error.to_string())
            }
            Control::Field(field) => {
                let unavailable = self.edit_unavailable()?;
                self.tools
                    .begin_field(&inspected, &field, unavailable)
                    .map_err(|error| error.to_string())
            }
            Control::SubLayer => {
                let unavailable = self.edit_unavailable()?;
                self.tools
                    .begin_sub_layer(&inspected, unavailable)
                    .map_err(|error| error.to_string())
            }
            _ => Err("not a draft to begin".into()),
        }
    }

    /// The action of the open coordinate or field draft: its glyphs must
    /// all be in the font.
    fn field_draft_action(&mut self) -> Result<Action> {
        self.draft_glyphs()?;
        let inspected = inspector::inspect(
            self.session.world(),
            self.session.catalog(),
            self.session.selection(),
            self.session.generation(),
            self.session.history().document().revision(),
        );
        let unavailable = self.edit_unavailable()?;
        self.tools
            .build_action(&inspected, unavailable)
            .map_err(|error| error.to_string())
    }

    /// Refuses an open draft whose text has a glyph the font lacks.
    fn draft_glyphs(&mut self) -> Result<()> {
        let snapshot = self.tools.draft_snapshot().ok_or("no draft")?;
        let layout = self
            .text
            .layout(&snapshot.display_text, 18.0, None)
            .map_err(|error| error.to_string())?;
        if !layout.missing_glyphs().is_empty() {
            return Err("missing font glyphs: not applied; draft preserved".into());
        }
        Ok(())
    }

    /// The zone overlay toggle, the zone palette rows and the zone
    /// management rows. Edits leave as Session actions; the Session checks
    /// the grant, the revision and every refusal again.
    fn zone_control(&mut self, control: Control) -> Result<()> {
        let expected = self.session.history().document().revision();
        let plane = self.session.catalog().view().0.to_owned();
        let chosen = match self.tools.zone_choice() {
            Some(ZoneChoice::Zone(zone)) => Some(zone.clone()),
            _ => None,
        };
        match control {
            Control::ZoneOverlay => self.tools.toggle_zones().map(|_| ()),
            Control::ZonePalette(choice) => {
                self.tools
                    .choose_zone(self.session.world(), self.session.catalog(), choice)
            }
            Control::ZoneName => self.tools.begin_zone_name(
                self.session.world(),
                self.session.catalog(),
                expected,
                self.edit_unavailable()?,
            ),
            Control::ZoneCreate(parent) => self.tools.begin_zone_create(
                self.session.world(),
                self.session.catalog(),
                parent,
                expected,
                self.edit_unavailable()?,
            ),
            Control::ZoneParents => self
                .tools
                .toggle_parent_choices(self.session.world(), self.session.catalog())
                .map(|_| ()),
            Control::ZoneParent(parent) => {
                let zone = chosen.ok_or("choose a zone in the zone list first")?;
                // A choice closes the list, as a menu would.
                if self.tools.parent_choices_open() {
                    let _ = self
                        .tools
                        .toggle_parent_choices(self.session.world(), self.session.catalog());
                }
                return self.action(Action::SetZoneParent {
                    plane,
                    zone,
                    parent,
                    expected,
                });
            }
            Control::ZoneDelete => {
                let zone = chosen.ok_or("choose a zone in the zone list first")?;
                return self.action(Action::DeleteZone {
                    plane,
                    zone,
                    expected,
                });
            }
            _ => Ok(()),
        }
        .map_err(|error| error.to_string())
    }

    /// The anchor list and editing rows. Edits leave as Session actions;
    /// the Session checks the grant, the view, the revision and every
    /// refusal again.
    fn anchor_control(&mut self, control: Control) -> Result<()> {
        let expected = self.session.history().document().revision();
        let (world, catalog) = (self.session.world(), self.session.catalog());
        let action = match control {
            Control::AnchorChoose(anchor) => {
                return self
                    .tools
                    .choose_anchor(world, catalog, &anchor)
                    .map_err(|error| error.to_string());
            }
            Control::AnchorCreate => {
                return self
                    .tools
                    .begin_anchor_create(
                        catalog,
                        self.session.selection(),
                        expected,
                        self.edit_unavailable()?,
                    )
                    .map_err(|error| error.to_string());
            }
            Control::AnchorMove => self.tools.move_anchor_action(
                world,
                catalog,
                self.session.selection(),
                expected,
                self.edit_unavailable()?,
            ),
            Control::AnchorDelete => {
                self.tools
                    .delete_anchor_action(world, catalog, expected, self.edit_unavailable()?)
            }
            _ => return Ok(()),
        }
        .map_err(|error| error.to_string())?;
        self.action(action)
    }

    /// The action of the open new-anchor draft: its glyphs must all be in
    /// the font, as for field drafts.
    fn anchor_draft_action(&mut self) -> Result<Action> {
        self.draft_glyphs()?;
        let unavailable = self.edit_unavailable()?;
        self.tools
            .anchor_action(self.session.world(), self.session.catalog(), unavailable)
            .map_err(|error| error.to_string())
    }

    /// The selected object's portal rows. Edits leave as Session actions;
    /// the Session checks the grant, the object's view, the revision and
    /// the target again.
    fn portal_control(&mut self, control: Control) -> Result<()> {
        let expected = self.session.history().document().revision();
        let (world, catalog) = (self.session.world(), self.session.catalog());
        let selection = self.session.selection();
        let action = match control {
            Control::PortalAnchors | Control::PortalPick => {
                let step = if control == Control::PortalAnchors {
                    PortalStep::Anchors
                } else {
                    PortalStep::PickTile
                };
                return self
                    .tools
                    .toggle_portal_step(
                        world,
                        catalog,
                        selection,
                        step,
                        expected,
                        self.edit_unavailable()?,
                    )
                    .map(|_| ())
                    .map_err(|error| error.to_string());
            }
            Control::PortalLocation => {
                return self
                    .tools
                    .begin_portal_location(
                        world,
                        catalog,
                        selection,
                        expected,
                        self.edit_unavailable()?,
                    )
                    .map_err(|error| error.to_string());
            }
            Control::PortalAnchor { plane, anchor } => self.tools.portal_anchor_action(
                world,
                catalog,
                selection,
                (&plane, &anchor),
                self.edit_unavailable()?,
            ),
            Control::PortalClear => self.tools.clear_portal_action(
                world,
                catalog,
                selection,
                expected,
                self.edit_unavailable()?,
            ),
            _ => return Ok(()),
        }
        .map_err(|error| error.to_string())?;
        self.action(action)
    }

    /// A click on the view while the portal pick step is open: the tile
    /// under it, through the exact cell mask, becomes the target. A miss
    /// keeps the step open.
    fn pick_portal_target(&mut self, x: u32, y: u32) -> Result<()> {
        self.refuse_while_paused()?;
        loader::revalidate(
            self.session.history().document().source(),
            self.session.catalog(),
            self.session.resources(),
            PreviewLimits::default(),
        )
        .map_err(|error| error.to_string())?;
        let cell = self
            .prepared
            .pick(self.view.frame_revision, x, y, true)
            .map_err(|error| error.to_string())?
            .ok_or("no tile at this pixel: click a tile of the view, or press Esc")?;
        let unavailable = self.blocked.is_some() || self.edit_paused()?;
        let action = self
            .tools
            .portal_pick_action(
                self.session.world(),
                self.session.catalog(),
                self.session.selection(),
                &cell,
                unavailable,
            )
            .map_err(|error| error.to_string())?;
        self.action(action)
    }

    /// The action of the open typed portal location: its glyphs must all
    /// be in the font, as for field drafts.
    fn portal_draft_action(&mut self) -> Result<Action> {
        self.draft_glyphs()?;
        let unavailable = self.edit_unavailable()?;
        self.tools
            .portal_location_action(
                self.session.world(),
                self.session.catalog(),
                self.session.selection(),
                unavailable,
            )
            .map_err(|error| error.to_string())
    }

    /// The action of the open zone draft: its glyphs must all be in the
    /// font, as for field drafts.
    fn zone_draft_action(&mut self) -> Result<Action> {
        self.draft_glyphs()?;
        let unavailable = self.edit_unavailable()?;
        self.tools
            .zone_action(self.session.world(), self.session.catalog(), unavailable)
            .map_err(|error| error.to_string())
    }

    fn frame(&self, cells: bool) -> Result<FrameOutput> {
        let mut renderer = ReferenceRenderer::new(offscreen_target(
            self.view.camera.width,
            self.view.camera.height,
        ))
        .map_err(|error| error.to_string())?;
        renderer
            .render(RenderRequest {
                scene: if cells {
                    &self.prepared.cell_scene
                } else {
                    &self.prepared.scene
                },
                resources: self.prepared.resources.clone(),
            })
            .map_err(|error| error.to_string())
    }

    fn workspace_frame(&mut self) -> Result<FrameOutput> {
        self.refresh_ui();
        let presentation = workspace_presentation(self)?;
        let mut renderer = ReferenceRenderer::new(offscreen_target(
            self.view.camera.width,
            self.view.camera.height,
        ))
        .map_err(|error| error.to_string())?;
        renderer
            .render(RenderRequest {
                scene: &presentation.scene,
                resources: presentation.resources,
            })
            .map_err(|error| error.to_string())
    }

    fn capture(&mut self, name: &str) -> Result<()> {
        // CPU evidence includes the exact shared-renderer workspace composition;
        // the separate World-only frame() remains authoritative for semantic picks.
        let frame = self.workspace_frame()?;
        let mut frame = tilewright_editor_preview::ReferenceFrame {
            width: frame.width,
            height: frame.height,
            rgba8: frame.rgba8,
        };
        // While project art is loaded, every evidence frame carries the
        // project-art mark below the workspace, and its record says so.
        let project_art = self.session.catalog().project_art_resources();
        let mark_rows = tilewright_editor_preview::mark::rows(frame.width);
        if project_art > 0 {
            frame = tilewright_editor_preview::mark::marked(&frame)
                .ok_or_else(|| "the evidence frame could not be marked".to_owned())?;
        }
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, frame.width, frame.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .map_err(|error| error.to_string())?
                .write_image_data(&frame.rgba8)
                .map_err(|error| error.to_string())?;
        }
        self.evidence.retain(&format!("{name}.png"), &bytes)?;
        let mut frame_record = serde_json::json!({
            "format":"tilewright.prototype-frame/1", "path":"cpu-reference", "frame_generation":self.view.frame_revision,
            "source_revision":tilewright_editor_document::revision_hex(&self.session.world().source_digest()),
            "committed_revision":tilewright_editor_document::revision_hex(&self.session.history().document().revision()),
            "catalog_revision":tilewright_editor_document::revision_hex(&self.prepared.catalog_revision),
            "width":frame.width,"height":frame.height,"status":self.session.status().to_string(),
            "toolkit":tilewright_editor_document::TOOLKIT_VERSION,"renderer":"0.10.0"
        });
        // Only while hovering with the Fill or Replace rule, so other frames
        // are unchanged.
        if let (Some(preview), Some(record)) = (self.fill_frame(), frame_record.as_object_mut()) {
            record.insert("fill_preview".into(), preview);
        }
        // Only while a terrain edit's result preview shows, so other frames
        // are unchanged.
        if let (Some(preview), Some(record)) =
            (self.transition_frame(), frame_record.as_object_mut())
        {
            record.insert("transition_preview".into(), preview);
        }
        // Only while a road is drawn, so other frames are unchanged.
        if let (Some(road), Some(record)) = (self.road_frame(), frame_record.as_object_mut()) {
            record.insert("road".into(), road);
        }
        // Only while an area erase is dragged, so other frames are
        // unchanged.
        if let (Some(preview), Some(record)) =
            (self.area_erase_frame(), frame_record.as_object_mut())
        {
            record.insert("erase_preview".into(), preview);
        }
        // Only while objects are scattered, so other frames are unchanged.
        if let (Some(preview), Some(record)) = (self.scatter_frame(), frame_record.as_object_mut())
        {
            record.insert("scatter_preview".into(), preview);
        }
        // Only while a sculpt stroke runs, so other frames are unchanged.
        if let (Some(preview), Some(record)) = (self.sculpt_frame(), frame_record.as_object_mut()) {
            record.insert("sculpt_preview".into(), preview);
        }
        // Only while the view window is away from the catalog's view, so
        // other frames are unchanged.
        let home = self.session.catalog().home_bounds();
        if let (true, Some(record)) = (self.view.bounds != home, frame_record.as_object_mut()) {
            let (plane, layer, bounds) = self.session.catalog().view();
            record.insert(
                "view".into(),
                serde_json::json!({"plane": plane, "layer": layer, "bounds": bounds, "editable": self.session.catalog().editable()}),
            );
        }
        // Only while project art is loaded, so other frames are unchanged.
        if let (true, Some(record)) = (project_art > 0, frame_record.as_object_mut()) {
            record.insert(
                "project_art".into(),
                serde_json::json!({"resources": project_art, "mark_rows": mark_rows}),
            );
        }
        self.evidence.retain(
            &format!("{name}.json"),
            serde_json::to_string_pretty(&frame_record)
                .map_err(|error| error.to_string())?
                .as_bytes(),
        )
    }

    /// The frame evidence's `fill_preview` member: the hovered fill and what
    /// it would change, or why it would be refused.
    fn fill_frame(&self) -> Option<serde_json::Value> {
        let Some(Ok(Action::FillTerrain {
            x,
            y,
            proto,
            contiguous,
            by_terrain,
            ..
        })) = self.hovered_fill()
        else {
            return None;
        };
        let mut record = serde_json::json!({
            "rule": if contiguous { "fill" } else { "replace" },
            "at": [x, y],
            "proto": proto.as_deref().map(terminal_field),
        });
        // Only when matching by terrain, as the action records it.
        if by_terrain {
            record["by_terrain"] = true.into();
        }
        match (
            self.fill_changes(),
            self.hover.preview.as_ref().map(|p| &p.changes),
        ) {
            (Some(cells), _) => {
                record["cells"] = cells.len().into();
                record["first"] = cells.iter().take(8).copied().collect::<Vec<_>>().into();
            }
            (None, Some(Err(reason))) => record["refused"] = terminal_field(reason).into(),
            _ => {}
        }
        Some(record)
    }

    /// The frame evidence's `sculpt_preview` member: the running sculpt
    /// stroke, what its release would change and leave out, or why it would
    /// be refused.
    fn sculpt_frame(&self) -> Option<serde_json::Value> {
        if let Some(preview) = self.line_preview() {
            return Some(line_frame(&preview));
        }
        let preview = self.sculpt_preview()?;
        // Raise and lower keep their shape; a flatten names its target in
        // place of the amount, and its cells already there in place of
        // those at the end; a smooth its kernel, and its cells already even.
        let (goal, value, kept) = match preview.goal {
            SculptGoal::Amount(amount) => ("amount", serde_json::json!(amount), "at_end"),
            SculptGoal::Target(target) => ("target", serde_json::json!(target), "at_target"),
            SculptGoal::Kernel(kernel) => ("kernel", serde_json::json!(kernel), "even"),
        };
        let mut record = serde_json::json!({
            goal: value,
            "cells": preview.covered,
        });
        match &preview.plan {
            Ok(counts) => {
                record["changes"] = counts.changes.len().into();
                record[kept] = counts.at_end.into();
                record["missing"] = counts.missing.into();
                // Only when kept walkable, so every other record keeps its
                // shape.
                if preview.walkable {
                    record["walkable"] = true.into();
                    record["held"] = counts.held.into();
                }
                record["first"] = counts
                    .changes
                    .iter()
                    .take(8)
                    .copied()
                    .collect::<Vec<_>>()
                    .into();
                // Only when some change has no tile drawn, so every other
                // record keeps its shape.
                if !counts.undrawn.is_empty() {
                    record["undrawn"] = serde_json::json!({
                        "count": counts.undrawn.len(),
                        "first": counts.undrawn.iter().take(8).copied().collect::<Vec<_>>(),
                    });
                }
            }
            Err(reason) => record["refused"] = terminal_field(reason).into(),
        }
        Some(record)
    }

    /// Select a visible object with `capability` through the ordinary mask.
    /// Move and field edits take the first such object; deletion takes the
    /// last, so a scripted deletion leaves the earlier edited object alone.
    fn select_visible_object(&mut self, capability: Capability) -> Result<()> {
        let frame = self.frame(false)?;
        let eligible = |(id, key): (&SemanticId, &SelectionKey)| {
            let SelectionKey::Object { uid } = key else {
                return None;
            };
            let (world, catalog) = (self.session.world(), self.session.catalog());
            let granted = match capability {
                Capability::Move => catalog.can_move(world, uid),
                Capability::Field => !catalog.editable_fields(world, uid).is_empty(),
                Capability::Delete => catalog.can_delete(world, uid),
            };
            // The scripted move and deletion leave the objects whose portal
            // the portal step edits alone.
            let granted = granted
                && (capability == Capability::Field || !catalog.can_edit_portal(world, uid));
            if !granted {
                return None;
            }
            pixel_for(&frame, *id)
        };
        let hit = if capability == Capability::Delete {
            self.prepared.picks.iter().rev().find_map(eligible)
        } else {
            self.prepared.picks.iter().find_map(eligible)
        }
        .ok_or("no visible object with the requested edit capability in reference mask")?;
        self.tools.set_mode(ToolMode::Select);
        // The script means this object, not the next one down.
        self.forget_stack();
        self.click(hit.0, hit.1)
    }

    fn select_empty_cell(&mut self) -> Result<()> {
        let frame = self.frame(true)?;
        // The authored neutral sample explicitly leaves (6,4) empty. The
        // ordinary mask path must find and select that cell before painting.
        let hit = self
            .prepared
            .cell_picks
            .iter()
            .find_map(|(id, key)| match key {
                SelectionKey::Cell { x: 6, y: 4, .. } => pixel_for(&frame, *id),
                _ => None,
            })
            .ok_or("neutral empty cell is not selectable")?;
        self.tools.set_mode(ToolMode::Terrain);
        self.click(hit.0, hit.1)
    }

    /// Enter Place mode, choose the last palette prototype through its row
    /// control, and click the neutral sample's empty demonstration tile
    /// through the exact cell mask.
    fn place_demo(&mut self) -> Result<()> {
        self.control(Control::Place)?;
        let proto = tools::object_palette(self.session.catalog())
            .last()
            .map(|proto| (*proto).to_owned())
            .ok_or(NOTHING_TO_PLACE)?;
        self.control(Control::PlacePalette(proto))?;
        self.place_on_tile(DEMO_PLACE_TILE)
    }

    /// Palette search: focus the filter, type the demonstration filter,
    /// capture the narrowed palette with its thumbnails, then choose the
    /// first matching row and place it on the search demonstration tile.
    fn search_demo(&mut self) -> Result<()> {
        self.control(Control::Place)?;
        self.control(Control::PaletteFilter)?;
        self.tools
            .input(DEMO_FILTER)
            .map_err(|error| error.to_string())?;
        self.capture("palette")?;
        let proto = self
            .tools
            .filtered_palette(self.session.catalog())
            .first()
            .map(|proto| (*proto).to_owned())
            .ok_or("the demonstration filter matches no prototype")?;
        self.control(Control::ApplyDraft)?;
        self.control(Control::PlacePalette(proto))?;
        self.place_on_tile(DEMO_SEARCH_TILE)
    }

    /// Click the empty neutral tile `(x, y)` in Place mode through the
    /// exact cell mask.
    fn place_on_tile(&mut self, (x, y): (i64, i64)) -> Result<()> {
        let frame = self.frame(true)?;
        let hit = self
            .prepared
            .cell_picks
            .iter()
            .find_map(|(id, key)| match key {
                SelectionKey::Cell { x: cx, y: cy, .. } if (*cx, *cy) == (x, y) => {
                    pixel_for(&frame, *id)
                }
                _ => None,
            })
            .ok_or("neutral demonstration tile is not in the cell mask")?;
        self.place_at(hit.0, hit.1)
    }

    /// Press, drag and capture a 3x3 brush stroke mid-gesture with its live
    /// preview, then cancel it with Esc as a native user would: nothing is
    /// prepared and the World is unchanged. The stroke crosses terrain that
    /// already holds the chosen value, which the preview leaves unmarked.
    fn stroke_preview_demo(&mut self) -> Result<()> {
        let frame = self.frame(true)?;
        let pixel = |cell: [i64; 2]| {
            self.prepared
                .cell_picks
                .iter()
                .find_map(|(id, key)| match key {
                    SelectionKey::Cell { x, y, .. } if [*x, *y] == cell => pixel_for(&frame, *id),
                    _ => None,
                })
                .ok_or("demonstration stroke cell is not in the cell mask")
        };
        let (start, end) = (pixel(DEMO_STROKE[0])?, pixel(DEMO_STROKE[1])?);
        let brush = self.tools.brush();
        self.tools.set_brush(tilewright_editor_ui::brush::Brush {
            shape: tilewright_editor_ui::brush::BrushShape::Square,
            radius: 1,
        });
        let result = self
            .begin_stroke(start.0, start.1)
            .and_then(|()| self.stroke_sample(end.0, end.1))
            .and_then(|()| self.capture("stroke-preview"));
        if self.tools.stroke().is_some() {
            native_key(self, Keycode::Escape)?;
        }
        self.tools.set_brush(brush);
        // The cancellation notice is for an interactive author; later
        // scripted captures keep their plain status.
        self.notice = None;
        result
    }

    /// Terrain mode's Fill and Replace rules: hover a grass cell with Fill
    /// and the chosen sand, capture the preview; choose grass, hover sand
    /// with Replace, capture; click to replace, capture the saved result,
    /// Undo. The World is as it was; the brush rule and the
    /// terrain choice are restored.
    fn fill_demo(&mut self) -> Result<()> {
        self.control(Control::Terrain)?;
        let chosen = self.tools.terrain_choice().cloned();
        let frame = self.frame(true)?;
        let pixel = |cell: [i64; 2]| {
            self.prepared
                .cell_picks
                .iter()
                .find_map(|(id, key)| match key {
                    SelectionKey::Cell { x, y, .. } if [*x, *y] == cell => pixel_for(&frame, *id),
                    _ => None,
                })
                .ok_or("demonstration fill cell is not in the cell mask")
        };
        let (fill, replace) = (pixel(DEMO_FILL[0])?, pixel(DEMO_FILL[1])?);
        let palette = tools::terrain_palette(self.session.catalog());
        let (Some(first), Some(last)) = (palette.first(), palette.last()) else {
            return Err("empty demo terrain palette".into());
        };
        let (first, last) = (first.clone(), last.clone());
        let result = (|| {
            self.control(Control::Palette {
                grid: last.grid.clone(),
                prototype: last.prototype.clone(),
            })?;
            self.control(Control::TerrainRule(TerrainRule::Fill))?;
            self.hover_at(Some(fill));
            self.capture("fill-preview")?;
            self.control(Control::Palette {
                grid: first.grid.clone(),
                prototype: first.prototype.clone(),
            })?;
            self.control(Control::TerrainRule(TerrainRule::Replace))?;
            self.hover_at(Some(replace));
            self.capture("replace-preview")?;
            self.fill_at(replace.0, replace.1)?;
            self.capture("replace-pending")?;
            self.action(Action::Undo)
        })();
        self.tools.set_terrain_rule(TerrainRule::Brush);
        if let Some(choice) = chosen {
            self.tools
                .choose_terrain(self.session.catalog(), &choice.grid, &choice.prototype)
                .map_err(|error| error.to_string())?;
        }
        self.hover_at(None);
        result
    }

    /// Terrain mode's scatter palettes: choose the catalog's first palette
    /// and drag a 3x3 brush over the grass columns through the ordinary
    /// press, drag and release. The seed comes from the session's random
    /// source, which the demonstration seeds, so the drawn values are the
    /// same on every run. Capture the live preview mid-gesture and the
    /// saved result, twice as before; the brush and the terrain
    /// choice are restored.
    fn scatter_demo(&mut self) -> Result<()> {
        self.control(Control::Terrain)?;
        let chosen = self.tools.terrain_choice().cloned();
        let palette = self
            .session
            .catalog()
            .editing()
            .palettes
            .keys()
            .next()
            .cloned()
            .ok_or("the catalog names no scatter palette")?;
        self.control(Control::ScatterPalette(palette))?;
        let frame = self.frame(true)?;
        let pixel = |cell: [i64; 2]| {
            self.prepared
                .cell_picks
                .iter()
                .find_map(|(id, key)| match key {
                    SelectionKey::Cell { x, y, .. } if [*x, *y] == cell => pixel_for(&frame, *id),
                    _ => None,
                })
                .ok_or("demonstration scatter cell is not in the cell mask")
        };
        let (start, end) = (pixel(DEMO_SCATTER[0])?, pixel(DEMO_SCATTER[1])?);
        let brush = self.tools.brush();
        self.tools.set_brush(tilewright_editor_ui::brush::Brush {
            shape: tilewright_editor_ui::brush::BrushShape::Square,
            radius: 1,
        });
        let result = self
            .begin_stroke(start.0, start.1)
            .and_then(|()| self.stroke_sample(end.0, end.1))
            .and_then(|()| self.capture("scatter-preview"))
            .and_then(|()| self.finish_stroke());
        self.tools.set_brush(brush);
        result?;
        self.capture("scatter")?;
        self.capture("scattered")?;
        if let Some(choice) = chosen {
            self.tools
                .choose_terrain(self.session.catalog(), &choice.grid, &choice.prototype)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// Terrain mode's Road rule: choose the last terrain of the palette (the
    /// sample's sand), click the road's points with a one-cell brush,
    /// capture the preview, press Enter to build it and capture the result
    /// (twice, as before); the rule and the brush are restored.
    fn road_demo(&mut self) -> Result<()> {
        self.control(Control::Terrain)?;
        let last = tools::terrain_palette(self.session.catalog())
            .last()
            .cloned()
            .ok_or("empty demo terrain palette")?;
        self.control(Control::Palette {
            grid: last.grid,
            prototype: last.prototype,
        })?;
        self.control(Control::TerrainRule(TerrainRule::Road))?;
        let brush = self.tools.brush();
        self.tools
            .set_brush(tilewright_editor_ui::brush::Brush::default());
        let frame = self.frame(true)?;
        let pixels = DEMO_ROAD
            .iter()
            .map(|&cell| {
                self.prepared
                    .cell_picks
                    .iter()
                    .find_map(|(id, key)| match key {
                        SelectionKey::Cell { x, y, .. } if [*x, *y] == cell => {
                            pixel_for(&frame, *id)
                        }
                        _ => None,
                    })
                    .ok_or("demonstration road point is not in the cell mask")
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let result = (|| {
            for (x, y) in pixels {
                self.road_click(x, y)?;
            }
            self.capture("road-preview")?;
            self.finish_road()?;
            self.capture("road")?;
            self.capture("road-built")
        })();
        self.tools.drop_road();
        self.tools.set_brush(brush);
        self.tools.set_terrain_rule(TerrainRule::Brush);
        result
    }

    /// Zone mode: capture the overlay and legend, then paint the last zone
    /// of the palette down a column with a one-cell brush through the
    /// ordinary press, drag and release, capturing the live preview
    /// mid-gesture and the saved result (twice, as before).
    fn zone_demo(&mut self) -> Result<()> {
        self.control(Control::Zone)?;
        self.capture("zones")?;
        let zone = tools::zone_palette(self.session.world(), self.session.catalog())
            .last()
            .map(|zone| (*zone).to_owned())
            .ok_or("the plane defines no zone to paint")?;
        self.control(Control::ZonePalette(ZoneChoice::Zone(zone)))?;
        let frame = self.frame(true)?;
        let pixel = |cell: [i64; 2]| {
            self.prepared
                .cell_picks
                .iter()
                .find_map(|(id, key)| match key {
                    SelectionKey::Cell { x, y, .. } if [*x, *y] == cell => pixel_for(&frame, *id),
                    _ => None,
                })
                .ok_or("demonstration zone cell is not in the cell mask")
        };
        let (start, end) = (pixel(DEMO_ZONE_STROKE[0])?, pixel(DEMO_ZONE_STROKE[1])?);
        let brush = self.tools.brush();
        self.tools
            .set_brush(tilewright_editor_ui::brush::Brush::default());
        let result = self
            .begin_stroke(start.0, start.1)
            .and_then(|()| self.stroke_sample(end.0, end.1))
            .and_then(|()| self.capture("zone-stroke-preview"))
            .and_then(|()| self.finish_stroke());
        self.tools.set_brush(brush);
        result?;
        self.capture("zone-stroke")?;
        self.capture("zone-painted")
    }

    /// Zone management: rename a zone's display name, create a child zone
    /// and paint one tile with it, try to delete it while that tile holds
    /// it (the refusal is captured), undo the paint and delete it. Every
    /// edit is saved at once through the ordinary controls.
    fn zone_manage_demo(&mut self) -> Result<()> {
        self.control(Control::Zone)?;
        self.action(Action::ClearSelection)?;
        self.control(Control::ZonePalette(ZoneChoice::Zone(
            DEMO_RENAMED_ZONE.into(),
        )))?;
        self.control(Control::ZoneName)?;
        self.tools.select_all().map_err(|error| error.to_string())?;
        self.tools
            .input(DEMO_ZONE_NAME)
            .map_err(|error| error.to_string())?;
        self.control(Control::ApplyDraft)?;
        self.capture("zone-rename")?;
        self.control(Control::ZoneCreate(Some(DEMO_RENAMED_ZONE.into())))?;
        self.tools
            .input(&format!("{DEMO_NEW_ZONE} {DEMO_NEW_ZONE_NAME}"))
            .map_err(|error| error.to_string())?;
        self.control(Control::ApplyDraft)?;
        self.capture("zone-create")?;
        // The new zone is in the palette: paint one tile with it.
        self.control(Control::ZonePalette(ZoneChoice::Zone(DEMO_NEW_ZONE.into())))?;
        let frame = self.frame(true)?;
        let [x, y] = DEMO_NEW_ZONE_TILE;
        let at = self
            .prepared
            .cell_picks
            .iter()
            .find_map(|(id, key)| match key {
                SelectionKey::Cell { x: cx, y: cy, .. } if (*cx, *cy) == (x, y) => {
                    pixel_for(&frame, *id)
                }
                _ => None,
            })
            .ok_or("demonstration zone tile is not in the cell mask")?;
        let brush = self.tools.brush();
        self.tools
            .set_brush(tilewright_editor_ui::brush::Brush::default());
        let result = self
            .begin_stroke(at.0, at.1)
            .and_then(|()| self.finish_stroke());
        self.tools.set_brush(brush);
        result?;
        self.capture("zone-created")?;
        // A tile holds it now: the window shows the Delete row disabled,
        // with the reasons under it, so a press on it does nothing. The
        // capture shows that state; the Session's own refusal is tested.
        self.refresh_ui();
        if self
            .ui
            .widgets
            .iter()
            .any(|widget| widget.control == Some(Control::ZoneDelete) && widget.enabled)
        {
            return Err("the Delete row of a used zone is enabled".into());
        }
        self.capture("zone-delete-refused")?;
        self.action(Action::Undo)?;
        self.control(Control::ZoneDelete)?;
        self.capture("zone-delete")?;
        self.capture("zone-deleted")
    }

    /// Select tile `at` of the view through the exact cell mask, as a click
    /// in Anchor mode does.
    fn select_tile(&mut self, [x, y]: [i64; 2]) -> Result<()> {
        let frame = self.frame(true)?;
        let hit = self
            .prepared
            .cell_picks
            .iter()
            .find_map(|(id, key)| match key {
                SelectionKey::Cell { x: cx, y: cy, .. } if (*cx, *cy) == (x, y) => {
                    pixel_for(&frame, *id)
                }
                _ => None,
            })
            .ok_or("demonstration anchor tile is not in the cell mask")?;
        self.click(hit.0, hit.1)
    }

    /// Anchor mode: capture the badges and the list, create an anchor on a
    /// selected tile, move it to another, show that the anchor a portal
    /// names cannot be deleted (the window's disabled row and its reasons
    /// are captured), then delete the new one. Every edit is saved at once
    /// through the ordinary controls.
    fn anchor_demo(&mut self) -> Result<()> {
        self.control(Control::Anchor)?;
        self.action(Action::ClearSelection)?;
        self.capture("anchors")?;
        self.select_tile(DEMO_ANCHOR_TILE)?;
        self.control(Control::AnchorCreate)?;
        self.tools
            .input(DEMO_NEW_ANCHOR)
            .map_err(|error| error.to_string())?;
        self.control(Control::ApplyDraft)?;
        self.capture("anchor-create")?;
        self.capture("anchor-created")?;
        self.control(Control::AnchorChoose(DEMO_NEW_ANCHOR.into()))?;
        self.select_tile(DEMO_ANCHOR_MOVE)?;
        self.control(Control::AnchorMove)?;
        self.capture("anchor-move")?;
        // A portal names this one: the Delete row is disabled, with the
        // portals listed above it, so a press on it does nothing. The
        // capture shows that state; the Session's own refusal is tested.
        self.control(Control::AnchorChoose(DEMO_NAMED_ANCHOR.into()))?;
        self.refresh_ui();
        if self
            .ui
            .widgets
            .iter()
            .any(|widget| widget.control == Some(Control::AnchorDelete) && widget.enabled)
        {
            return Err("the Delete row of an anchor a portal names is enabled".into());
        }
        self.capture("anchor-delete-refused")?;
        self.control(Control::AnchorChoose(DEMO_NEW_ANCHOR.into()))?;
        self.control(Control::AnchorDelete)?;
        self.capture("anchor-delete")?;
        self.capture("anchor-deleted")
    }

    /// Select placed object `uid` through the exact object mask, in Select
    /// mode.
    fn select_object(&mut self, uid: &str) -> Result<()> {
        let frame = self.frame(false)?;
        let hit = self
            .prepared
            .picks
            .iter()
            .find_map(|(id, key)| match key {
                SelectionKey::Object { uid: found } if found == uid => pixel_for(&frame, *id),
                _ => None,
            })
            .ok_or("demonstration object is not in the object mask")?;
        self.tools.set_mode(ToolMode::Select);
        // The script means this object, not the next one down.
        self.forget_stack();
        self.click(hit.0, hit.1)
    }

    /// In the open pick step, click tile `at` through the exact cell mask.
    fn pick_portal_tile(&mut self, [x, y]: [i64; 2]) -> Result<()> {
        let frame = self.frame(true)?;
        let hit = self
            .prepared
            .cell_picks
            .iter()
            .find_map(|(id, key)| match key {
                SelectionKey::Cell { x: cx, y: cy, .. } if (*cx, *cy) == (x, y) => {
                    pixel_for(&frame, *id)
                }
                _ => None,
            })
            .ok_or("demonstration portal tile is not in the cell mask")?;
        self.pick_portal_target(hit.0, hit.1)
    }

    /// Portals: select a gate, open its anchor list and retarget it to
    /// another anchor; select the other gate and pick a target tile by
    /// click, first its own tile (saved with a warning, then undone) and
    /// then another one; then clear that portal. Every edit is saved at
    /// once through the ordinary controls.
    fn portal_demo(&mut self) -> Result<()> {
        self.select_object(DEMO_RETARGETED_GATE)?;
        self.capture("portal")?;
        self.control(Control::PortalAnchors)?;
        self.capture("portal-anchors")?;
        self.control(Control::PortalAnchor {
            plane: self.session.catalog().view().0.into(),
            anchor: DEMO_TARGET_ANCHOR.into(),
        })?;
        self.capture("portal-retarget")?;
        self.capture("portal-retargeted")?;
        self.select_object(DEMO_PICKED_GATE)?;
        let own = self
            .session
            .world()
            .object(DEMO_PICKED_GATE)
            .and_then(|object| object.at)
            .map(|[x, y]| [i64::from(x), i64::from(y)])
            .ok_or("the demonstration gate is not placed")?;
        self.control(Control::PortalPick)?;
        self.capture("portal-pick")?;
        self.pick_portal_tile(own)?;
        self.capture("portal-tile-warning")?;
        self.action(Action::Undo)?;
        self.control(Control::PortalPick)?;
        self.pick_portal_tile(DEMO_PORTAL_TILE)?;
        self.capture("portal-tile")?;
        self.capture("portal-tile-set")?;
        self.control(Control::PortalClear)?;
        self.capture("portal-clear")?;
        self.capture("portal-cleared")
    }

    fn demo_step(&mut self, step: usize) -> Result<bool> {
        match step {
            0 => {
                self.capture("before")?;
                self.select_visible_object(Capability::Move)?;
            }
            1 => {
                self.tools.set_mode(ToolMode::Move);
                self.nudge([1, 0])?;
                self.capture("pending")?;
            }
            2 => {
                self.action(Action::Undo)?;
                self.capture("cancel")?;
                self.nudge([1, 0])?;
                self.capture("after")?;
            }
            3 => {
                self.action(Action::Undo)?;
                self.capture("undo")?;
            }
            4 => {
                self.action(Action::Redo)?;
                self.capture("redo")?;
            }
            5 if grants_fields(self.session.catalog().editing()) => {
                self.select_visible_object(Capability::Field)?;
                self.field()?;
                self.capture("field")?;
            }
            6 if !self.session.catalog().editing().terrain.is_empty() => {
                self.select_empty_cell()?;
                let choice = tools::terrain_palette(self.session.catalog())
                    .into_iter()
                    .rfind(|choice| match self.session.selection() {
                        Some(SelectionKey::Cell { grid, .. }) => *grid == choice.grid,
                        _ => false,
                    })
                    .ok_or("empty demo terrain palette")?;
                self.tools
                    .choose_terrain(self.session.catalog(), &choice.grid, &choice.prototype)
                    .map_err(|error| error.to_string())?;
                self.paint()?;
                self.capture("terrain")?;
                self.stroke_preview_demo()?;
            }
            7 if !self.session.catalog().editing().objects.is_empty() => {
                self.select_visible_object(Capability::Delete)?;
                self.delete_selected()?;
                self.capture("delete")?;
                self.capture("deleted")?;
            }
            8 if !tools::object_palette(self.session.catalog()).is_empty() => {
                self.place_demo()?;
                self.capture("place")?;
                self.capture("placed")?;
            }
            9 if !tools::object_palette(self.session.catalog()).is_empty() => {
                self.search_demo()?;
                self.capture("search-place")?;
                self.capture("search-placed")?;
            }
            10 if self.session.catalog().editing().zones.paint => self.zone_demo()?,
            11 if self.session.catalog().editing().zones.manage
                && self.session.catalog().editing().zones.paint =>
            {
                self.zone_manage_demo()?;
            }
            12 if self.session.catalog().editing().anchors.edit => self.anchor_demo()?,
            13 if grants_portals(self.session.catalog().editing()) => self.portal_demo()?,
            14 if !self.session.catalog().editing().terrain.is_empty() => self.fill_demo()?,
            15 if !self.session.catalog().editing().palettes.is_empty() => self.scatter_demo()?,
            16 if !self.session.catalog().editing().terrain.is_empty() => self.road_demo()?,
            17 => return Ok(true),
            _ => {}
        }
        Ok(false)
    }

    fn demo_all(&mut self) -> Result<()> {
        for step in 0..18 {
            if self.demo_step(step)? {
                break;
            }
        }
        Ok(())
    }
}

/// Push a row naming zone `id` and record how to fit it: `variants` are
/// the `(prefix, suffix)` pairs around the id, widest first.
fn id_row(
    rows: &mut UiRows,
    fits: &mut Vec<(usize, IdText)>,
    id: &str,
    variants: Vec<(String, String)>,
    control: Option<Control>,
    enabled: bool,
    active: bool,
) {
    let (prefix, suffix) = variants[0].clone();
    fits.push((
        rows.len(),
        IdText::Id {
            id: id.into(),
            variants,
        },
    ));
    rows.push((format!("{prefix}{id}{suffix}"), control, enabled, active));
}

/// A stored text value on one line, its line breaks and controls as markers.
fn stored_breaks_marked(text: &str) -> String {
    tilewright_editor_ui::text_input::mark_stored_breaks(text).0
}

/// A row counting the markers in a stored text value, when it has any.
fn stored_breaks_row(
    row: &inspector::FieldRow<'_>,
) -> Option<(String, Option<Control>, bool, bool)> {
    let Some(tilewright_source::FieldValue::String(text)) = row.current else {
        return None;
    };
    tilewright_editor_ui::text_input::stored_break_hint(text)
        .map(|hint| (hint, None, row.editable, false))
}

fn field_description(row: &inspector::FieldRow<'_>) -> String {
    use tilewright_source::FieldType;
    if let Some(reason) = row.reason {
        return match reason {
            "Structured field is read-only" => "Read-only: grouped fields".into(),
            "Required field is absent; source must be repaired" => "Required value missing".into(),
            "Field has no editing capability" => "Read-only: editing not allowed".into(),
            "Field choices exceed input budget" => "Read-only: too many choices".into(),
            "Current value exceeds input budget" => "Read-only: value too long".into(),
            inspector::SET_BY_LOOK => "Set by its look: enter your own".into(),
            "Optional field is absent; enter a value to add it" => {
                "Optional: enter a value to add".into()
            }
            other => other.into(),
        };
    }
    match &row.spec.field_type {
        FieldType::Boolean => "Boolean: true or false".into(),
        FieldType::Integer { minimum, maximum } => format!("Integer ({minimum} to {maximum})"),
        FieldType::Number { minimum, maximum } => format!("Number ({minimum} to {maximum})"),
        FieldType::String { maximum_length, .. } => {
            format!("Text (max {maximum_length} characters)")
        }
        FieldType::Reference { target } => format!("Reference: {target}"),
        FieldType::Json => "Read-only: JSON value".into(),
        FieldType::List { .. } => "Read-only: list of values".into(),
        FieldType::Object { .. } => "Read-only: grouped fields".into(),
    }
}

fn pixel_for(frame: &FrameOutput, id: SemanticId) -> Option<(u32, u32)> {
    let index = u64::try_from(frame.semantic_ids.iter().position(|value| *value == id.0)?).ok()?;
    Some((
        u32::try_from(index % u64::from(frame.width)).ok()?,
        u32::try_from(index / u64::from(frame.width)).ok()?,
    ))
}

struct Evidence {
    root: SourceRoot,
    _lock: tilewright_source::SourceLock,
}
impl Evidence {
    fn new(root: SourceRoot) -> Result<Self> {
        let lock = root.lock().map_err(|error| error.to_string())?;
        Ok(Self { root, _lock: lock })
    }
    fn retain(&self, name: &str, bytes: &[u8]) -> Result<()> {
        if self.root.exists(name).map_err(|error| error.to_string())? {
            return Err(format!("evidence output already exists: {name}"));
        }
        let directory = self
            .root
            .directory("", false)
            .map_err(|error| error.to_string())?
            .ok_or("evidence root missing")?;
        let access = directory
            .own_access()
            .map_err(|error| error.to_string())?
            .new_file();
        directory
            .write(name, Some(&access), bytes)
            .map_err(|error| error.to_string())?;
        if !directory.sync().map_err(|error| error.to_string())? {
            return Err("evidence directory sync unavailable".into());
        }
        Ok(())
    }
}

#[allow(clippy::too_many_lines)]
fn native(mut app: Application, demo: bool) -> Result<()> {
    crate::native_input::configure_ime_ui()?;
    let sdl = sdl3::init().map_err(|error| error.to_string())?;
    let video = sdl.video().map_err(|error| error.to_string())?;
    let mut window = video
        .window("Tilewright offline prototype", 1280, 800)
        .position_centered()
        .resizable()
        .build()
        .map_err(|error| error.to_string())?;
    window
        .set_minimum_size(720, 480)
        .map_err(|error| error.to_string())?;
    let (width, height) = window.size_in_pixels();
    app.ui = WorkspaceUi::new(window.size(), (width, height));
    app.view.camera.width = width;
    app.view.camera.height = height;
    app.rebuild()?;
    let mut renderer = WgpuRenderer::new(TargetDescriptor {
        kind: TargetKind::Window,
        width,
        height,
        backend: BackendPreference::Automatic,
    })
    .map_err(|error| error.to_string())?;
    println!("native adapter={:?}", renderer.adapter());
    let mut events = sdl.event_pump().map_err(|error| error.to_string())?;
    let mut demo_step = 0;
    let mut next_demo = Instant::now() + Duration::from_millis(800);
    let mut dirty = true;
    let mut phase = None;
    let mut minimized = false;
    let mut input = crate::native_input::NativeInput::new(window.id());
    'running: loop {
        let batch: Vec<Event> = events.poll_iter().collect();
        input.begin_batch(batch.iter().any(|event| matches!(event,
            Event::TextInput { window_id, .. } | Event::TextEditing { window_id, .. } if *window_id == input.window_id)), app.tools.input_revision().map(|revision| revision.draft));
        for event in batch {
            if event
                .get_window_id()
                .is_some_and(|id| id != input.window_id)
            {
                continue;
            }
            if matches!(
                event,
                Event::Quit { .. }
                    | Event::Window {
                        win_event: WindowEvent::CloseRequested,
                        ..
                    }
            ) {
                break 'running;
            }
            if matches!(
                event,
                Event::KeyDown {
                    keycode: Some(Keycode::Q),
                    ..
                }
            ) && app.tools.draft_text().is_none()
            {
                break 'running;
            }
            if matches!(
                event,
                Event::Window {
                    win_event: WindowEvent::FocusLost | WindowEvent::Minimized,
                    ..
                }
            ) && app.tools.stroking()
            {
                app.interrupt_stroke();
                dirty = true;
            }
            let stroke_before = stroke_shape(&app);
            let hover_before = app.hover.cell.clone();
            let scroll_before = app.scrolls();
            let composing = app.tools.is_composing();
            let draft_before = app.tools.input_revision().map(|revision| revision.draft);
            let refocus = if let Event::MouseButtonDown { x, y, .. } = event {
                crate::viewport::physical_pixel([x, y], window.size(), window.size_in_pixels())
                    .is_some_and(|(x, y)| app.ui.hit(x, y) == Hit::Control(Control::EditDraft))
            } else {
                false
            };
            let result = native_clipboard_event(
                &mut app,
                &event,
                input.focused,
                || {
                    video
                        .clipboard()
                        .clipboard_text()
                        .map_err(|error| error.to_string())
                },
                |text| {
                    video
                        .clipboard()
                        .set_clipboard_text(text)
                        .map_err(|error| error.to_string())
                },
            )
            .or_else(|| native_text_event(&mut app, &event, &mut input))
            .unwrap_or_else(|| {
                native_event(
                    &mut app,
                    &mut renderer,
                    &window,
                    &event,
                    &mut minimized,
                    input.shift,
                )
            });
            if composing
                && !app.tools.is_composing()
                && !matches!(event, Event::TextInput { .. } | Event::TextEditing { .. })
            {
                input.cancel_composition();
                crate::native_input::clear_composition(&window)?;
            }
            let draft_after = app.tools.input_revision().map(|revision| revision.draft);
            if draft_before != draft_after {
                crate::native_input::clear_composition(&window)?;
            }
            if result.is_ok() && (refocus || (draft_before != draft_after && draft_after.is_some()))
            {
                input.refocus(event.get_timestamp());
            }
            let should_start = input.focused && !minimized && app.tools.draft_text().is_some();
            if should_start != input.started {
                if should_start {
                    video
                        .text_input()
                        .start_with_options(
                            &window,
                            sdl3::keyboard::TextInputOptions {
                                multiline: Some(false),
                                ..Default::default()
                            },
                        )
                        .map_err(|error| error.to_string())?;
                } else {
                    crate::native_input::clear_composition(&window)?;
                    video.text_input().stop(&window);
                }
                input.started = should_start;
            }
            dirty |= update_input_presentation(&mut app, scroll_before)
                || result.is_err()
                || stroke_before != stroke_shape(&app)
                || hover_before != app.hover.cell;
            if let Err(error) = result {
                eprintln!("{}", terminal_field(&error));
                app.notice = Some(error);
            }
        }
        if demo && !minimized && Instant::now() >= next_demo {
            if app.demo_step(demo_step)? {
                break 'running;
            }
            phase = demo_phase_label(&app, demo_step);
            demo_step += 1;
            next_demo = Instant::now() + Duration::from_millis(2500);
            dirty = true;
        }
        // A playing view is drawn again when its next frame is due, at most
        // about 60 times a second; a paused or still one never (ADR 0023).
        if !minimized && app.tick_playback(Instant::now()) {
            dirty = true;
        }
        if dirty && !minimized {
            if native_present(&mut app, &mut renderer, &mut window)?
                && let Some(name) = phase.take()
            {
                println!("native-phase={name}");
            }
            if input.started
                && let Some(geometry) = &app.displayed_text
            {
                update_ime_area(&video, &window, geometry);
            }
            dirty = false;
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    if input.started {
        video.text_input().stop(&window);
    }
    pollster::block_on(renderer.finish()).map_err(|error| error.to_string())?;
    println!("native window closed cleanly");
    Ok(())
}

/// Whether any field edit is granted, per uid or per prototype.
fn grants_fields(editing: &tilewright_editor_preview::EditingCapabilities) -> bool {
    !editing.fields.is_empty()
        || editing
            .objects
            .values()
            .any(|grant| !grant.fields.is_empty())
}

/// Whether any `editing.objects` entry grants portal editing.
fn grants_portals(editing: &tilewright_editor_preview::EditingCapabilities) -> bool {
    editing.objects.values().any(|grant| grant.portal)
}

/// Labels are logged after successful presentation; this does not own native handles.
fn demo_phase_label(app: &Application, step: usize) -> Option<&'static str> {
    let editing = app.session.catalog().editing();
    if (step == 5 && !grants_fields(editing))
        || (step == 6 && editing.terrain.is_empty())
        || ((7..=9).contains(&step) && editing.objects.is_empty())
        || (step == 10 && !editing.zones.paint)
        || (step == 11 && !(editing.zones.paint && editing.zones.manage))
        || (step == 12 && !editing.anchors.edit)
        || (step == 13 && !grants_portals(editing))
        || (step == 14 && editing.terrain.is_empty())
        || (step == 15 && editing.palettes.is_empty())
        || (step == 16 && editing.terrain.is_empty())
    {
        None
    } else {
        [
            "before",
            "pending",
            "after",
            "undo",
            "redo",
            "field",
            "terrain",
            "delete",
            "place",
            "palette",
            "zones",
            "zone-manage",
            "anchors",
            "portals",
            "fill",
            "scatter",
            "road",
        ]
        .get(step)
        .copied()
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn update_ime_area(
    video: &sdl3::VideoSubsystem,
    window: &sdl3::video::Window,
    geometry: &crate::workspace_render::EditableGeometry,
) {
    if let Some(caret) = geometry
        .layout
        .caret(crate::workspace_render::renderer_cursor(
            geometry.snapshot.display_selection.focus,
        ))
    {
        // Shared layout and clip are logical window coordinates, never DPI pixels.
        let area = sdl3::rect::Rect::new(
            geometry.clip.x as i32,
            geometry.clip.y as i32,
            geometry.clip.width as u32,
            geometry.clip.height as u32,
        );
        let cursor =
            (geometry.origin[0] + caret.x - geometry.clip.x).clamp(0.0, geometry.clip.width) as i32;
        video.text_input().set_rect(window, area, cursor);
    }
}

fn native_clipboard_event(
    app: &mut Application,
    event: &Event,
    focused: bool,
    read: impl FnOnce() -> Result<String>,
    write: impl FnOnce(&str) -> Result<()>,
) -> Option<Result<()>> {
    let Event::KeyDown {
        keycode: Some(key),
        keymod,
        repeat: false,
        ..
    } = event
    else {
        return None;
    };
    if !focused
        || app.tools.draft_text().is_none()
        || app.tools.is_composing()
        || !keymod.intersects(
            sdl3::keyboard::Mod::LCTRLMOD
                | sdl3::keyboard::Mod::RCTRLMOD
                | sdl3::keyboard::Mod::LGUIMOD
                | sdl3::keyboard::Mod::RGUIMOD,
        )
    {
        return None;
    }
    if !matches!(key, Keycode::C | Keycode::X | Keycode::V) {
        return None;
    }
    Some((|| {
        if *key == Keycode::V {
            let text = read()?;
            app.tools.input(&text).map_err(|error| error.to_string())
        } else {
            let snapshot = app.tools.draft_snapshot().ok_or("no draft")?;
            let range = snapshot.selection.range();
            if range.is_empty() {
                return Ok(());
            }
            write(&snapshot.committed[range])?;
            if *key == Keycode::X {
                app.tools.input("").map_err(|error| error.to_string())?;
            }
            Ok(())
        }
    })())
}

/// Testable routing uses real SDL event values without initializing SDL/GPU.
#[allow(clippy::too_many_lines)]
fn native_text_event(
    app: &mut Application,
    event: &Event,
    input: &mut crate::native_input::NativeInput,
) -> Option<Result<()>> {
    if event
        .get_window_id()
        .is_some_and(|id| id != input.window_id)
    {
        return Some(Ok(()));
    }
    if let Event::KeyDown { keymod, .. } | Event::KeyUp { keymod, .. } = event {
        input.shift =
            keymod.intersects(sdl3::keyboard::Mod::LSHIFTMOD | sdl3::keyboard::Mod::RSHIFTMOD);
    }
    match event {
        Event::Window {
            win_event: WindowEvent::FocusLost | WindowEvent::Minimized,
            ..
        } => {
            input.lose_focus();
            // A window without focus hovers nothing, and drags no rectangle.
            app.forget_hover();
            app.interrupt_capture();
            let result = if app.tools.draft_text().is_some() {
                app.tools
                    .cancel_preedit()
                    .map_err(|error| error.to_string())
            } else {
                Ok(())
            };
            if matches!(
                event,
                Event::Window {
                    win_event: WindowEvent::Minimized,
                    ..
                }
            ) {
                return None;
            }
            Some(result)
        }
        Event::Window {
            win_event: WindowEvent::FocusGained,
            timestamp,
            ..
        } => {
            input.gain_focus(*timestamp);
            None
        }
        Event::KeyUp {
            keycode: Some(Keycode::Return | Keycode::KpEnter),
            ..
        } => {
            input.return_released(app.tools.is_composing());
            Some(Ok(()))
        }
        Event::TextInput {
            text, timestamp, ..
        } => {
            if !input.text_allowed(
                app.tools.input_revision().map(|revision| revision.draft),
                *timestamp,
            ) {
                return Some(Ok(()));
            }
            if app.tools.is_composing() {
                input.text_activity();
            }
            Some(if input.focused && app.tools.draft_text().is_some() {
                app.tools.input(text).map_err(|error| error.to_string())
            } else {
                Ok(())
            })
        }
        Event::TextEditing {
            text,
            start,
            length,
            timestamp,
            ..
        } => {
            if !input.text_allowed(
                app.tools.input_revision().map(|revision| revision.draft),
                *timestamp,
            ) {
                return Some(Ok(()));
            }
            input.text_activity();
            Some(if input.focused && app.tools.draft_text().is_some() {
                app.tools
                    .update_preedit(text, *start, *length)
                    .map_err(|error| error.to_string())
            } else {
                Ok(())
            })
        }
        Event::KeyDown {
            keycode: Some(key),
            keymod,
            repeat,
            ..
        } => {
            if matches!(key, Keycode::Return | Keycode::KpEnter)
                && (!input.submit_allowed(app.tools.is_composing()) || *repeat)
            {
                return Some(Ok(()));
            }
            app.tools.draft_text()?;
            if !input.focused {
                return Some(Ok(()));
            }
            let command = keymod.intersects(
                sdl3::keyboard::Mod::LCTRLMOD
                    | sdl3::keyboard::Mod::RCTRLMOD
                    | sdl3::keyboard::Mod::LGUIMOD
                    | sdl3::keyboard::Mod::RGUIMOD,
            );
            let shift =
                keymod.intersects(sdl3::keyboard::Mod::LSHIFTMOD | sdl3::keyboard::Mod::RSHIFTMOD);
            Some(match key {
                Keycode::A if command => app.tools.select_all().map_err(|error| error.to_string()),
                Keycode::Left | Keycode::Right | Keycode::Home | Keycode::End
                    if !app.tools.is_composing() =>
                {
                    visual_move(app, *key, shift)
                }
                Keycode::Delete => app.tools.delete().map_err(|error| error.to_string()),
                Keycode::Escape if app.tools.is_composing() => {
                    input.cancel_composition();
                    app.tools
                        .cancel_preedit()
                        .map_err(|error| error.to_string())
                }
                _ => native_key(app, *key),
            })
        }
        _ => None,
    }
}
/// Local text revisions already fence presented input. Only actual panel
/// scrolling additionally changes pointer geometry without a model revision.
fn update_input_presentation(app: &mut Application, scroll_before: [usize; 3]) -> bool {
    if scroll_before != app.scrolls() {
        app.presented_generation = None;
    }
    !app.displayed_input_ready()
}

fn visual_move(app: &mut Application, key: Keycode, extend: bool) -> Result<()> {
    use tilewright_editor_ui::field_input::{cursor, shared_cursor};
    use tilewright_editor_ui::text_input::TextSelection;
    use tilewright_render_ui::VisualMotion;
    let snapshot = app.tools.draft_snapshot().ok_or("no current text draft")?;
    let shared = app.tools.shared_draft().ok_or("no current text draft")?;
    // The shared field's geometry of the current state, compiled once.
    let geometry =
        app.shared_field
            .current(&mut app.text, shared, &app.ui, snapshot.revision.draft)?;
    let layout = &geometry.layout;
    let motion = match key {
        Keycode::Left => VisualMotion::Left,
        Keycode::Right => VisualMotion::Right,
        Keycode::Home => VisualMotion::Home,
        _ => VisualMotion::End,
    };
    let anchor = crate::workspace_render::renderer_cursor(snapshot.display_selection.anchor);
    let current = crate::workspace_render::renderer_cursor(snapshot.display_selection.focus);
    let focus = if !extend
        && anchor.byte != current.byte
        && matches!(motion, VisualMotion::Left | VisualMotion::Right)
    {
        let a = layout.caret(anchor).ok_or("invalid anchor geometry")?;
        let f = layout.caret(current).ok_or("invalid focus geometry")?;
        let anchor_first =
            a.y.total_cmp(&f.y).then(a.x.total_cmp(&f.x)) != std::cmp::Ordering::Greater;
        let display = if anchor_first == (motion == VisualMotion::Left) {
            anchor
        } else {
            current
        };
        geometry
            .shared
            .text
            .snapshot
            .as_ref()
            .ok_or("shared field: no editable text")?
            .committed_cursor(shared_cursor(crate::workspace_render::model_cursor(
                display,
            )))
            .map(cursor)
            .map_err(|error| format!("shared field: {error}"))?
    } else {
        // The shared field steps in committed text itself.
        geometry
            .shared
            .text
            .step_caret(motion)
            .map(cursor)
            .map_err(|error| format!("shared field: {error}"))?
    };
    let selection = if extend {
        TextSelection {
            anchor: snapshot.selection.anchor,
            focus,
        }
    } else {
        TextSelection::caret(focus)
    };
    app.tools
        .set_selection(selection, snapshot.revision)
        .map_err(|error| error.to_string())
}

/// A press on the shared field: its own hit and stored-position mapping
/// (`committed_cursor`), with the layout's nearest position outside its
/// text clip.
fn shared_pointer(
    shared: &crate::shared_field::SharedGeometry,
    position: [f32; 2],
    nearest: tilewright_render_ui::TextCursor,
) -> Result<tilewright_editor_ui::text_input::TextCursor> {
    use tilewright_editor_ui::field_input::{cursor, shared_cursor};
    let hit = shared
        .text
        .hit(position)
        .unwrap_or_else(|| shared_cursor(crate::workspace_render::model_cursor(nearest)));
    shared
        .text
        .snapshot
        .as_ref()
        .ok_or("shared field: no editable text")?
        .committed_cursor(hit)
        .map(cursor)
        .map_err(|error| format!("shared field: {error}"))
}

fn native_event(
    app: &mut Application,
    renderer: &mut WgpuRenderer,
    window: &sdl3::video::Window,
    event: &Event,
    minimized: &mut bool,
    extend_selection: bool,
) -> Result<()> {
    match event {
        Event::Window {
            win_event: WindowEvent::Minimized,
            ..
        } => {
            *minimized = true;
            Ok(())
        }
        Event::Window {
            win_event:
                WindowEvent::Restored | WindowEvent::PixelSizeChanged(..) | WindowEvent::Resized(..),
            ..
        } => {
            let size = window.size_in_pixels();
            *minimized = size.0 == 0 || size.1 == 0;
            if *minimized {
                return Ok(());
            }
            renderer
                .resize(size.0, size.1)
                .map_err(|error| error.to_string())?;
            app.ui = WorkspaceUi::new(window.size(), size);
            app.view.camera.width = size.0;
            app.view.camera.height = size.1;
            app.reflow()
        }
        Event::MouseWheel {
            integer_y,
            mouse_x,
            mouse_y,
            ..
        } if !*minimized => {
            let Some((x, y)) = crate::viewport::physical_pixel(
                [*mouse_x, *mouse_y],
                window.size(),
                window.size_in_pixels(),
            ) else {
                return Ok(());
            };
            app.wheel(x, y, *integer_y);
            Ok(())
        }
        _ => native_input_event(
            app,
            event,
            window.size(),
            window.size_in_pixels(),
            *minimized,
            extend_selection,
        )
        .unwrap_or(Ok(())),
    }
}

/// Pointer and key routing that needs no window handle, so tests can drive
/// it with real SDL event values: presses, stroke drags and releases, and
/// world keys. `None` for every other event.
fn native_input_event(
    app: &mut Application,
    event: &Event,
    logical: (u32, u32),
    physical: (u32, u32),
    minimized: bool,
    extend_selection: bool,
) -> Option<Result<()>> {
    if let Event::MouseMotion { x, y, .. } = event {
        app.pointer_moved(crate::viewport::physical_pixel([*x, *y], logical, physical));
    }
    Some(match event {
        Event::MouseButtonDown {
            mouse_btn: MouseButton::Left,
            ..
        } if !minimized => native_pointer_event(app, event, logical, physical, extend_selection),
        Event::MouseMotion {
            mousestate, x, y, ..
        } if !minimized && app.tools.stroking() => {
            native_stroke_motion(app, [*x, *y], mousestate.left(), logical, physical)
        }
        Event::MouseMotion {
            mousestate, x, y, ..
        } if !minimized && app.capture_dragging() => {
            native_capture_motion(app, [*x, *y], mousestate.left(), logical, physical)
        }
        // A pointer that left the window hovers nothing; focus loss is
        // handled with the text input (`native_text_event`).
        Event::Window {
            win_event: WindowEvent::MouseLeave,
            ..
        } => {
            app.forget_hover();
            Ok(())
        }
        Event::MouseMotion { x, y, .. }
            if !minimized && matches!(app.tools.mode(), ToolMode::Terrain | ToolMode::Place) =>
        {
            native_hover(app, [*x, *y], logical, physical);
            Ok(())
        }
        Event::MouseButtonUp {
            mouse_btn: MouseButton::Left,
            x,
            y,
            ..
        } if app.tools.stroking() => native_stroke_release(app, [*x, *y], logical, physical),
        Event::MouseButtonUp {
            mouse_btn: MouseButton::Left,
            x,
            y,
            ..
        } if app.capture_dragging() => {
            capture_position(app, [*x, *y], logical, physical);
            app.finish_capture()
        }
        // Ctrl or Cmd with C is a text copy, never Copy area.
        Event::KeyDown {
            keycode: Some(Keycode::C),
            keymod,
            ..
        } if keymod.intersects(
            sdl3::keyboard::Mod::LCTRLMOD
                | sdl3::keyboard::Mod::RCTRLMOD
                | sdl3::keyboard::Mod::LGUIMOD
                | sdl3::keyboard::Mod::RGUIMOD,
        ) =>
        {
            Ok(())
        }
        Event::KeyDown {
            keycode: Some(key),
            repeat: false,
            ..
        } => native_key(app, *key),
        _ => return None,
    })
}

fn native_pointer_event(
    app: &mut Application,
    event: &Event,
    logical: (u32, u32),
    physical: (u32, u32),
    extend: bool,
) -> Result<()> {
    let Event::MouseButtonDown {
        mouse_btn: MouseButton::Left,
        x,
        y,
        clicks,
        ..
    } = event
    else {
        return Ok(());
    };
    native_pointer_selection(app, [*x, *y], logical, physical, extend, *clicks)
}

#[cfg(test)]
fn native_pointer(
    app: &mut Application,
    position: [f32; 2],
    logical: (u32, u32),
    physical: (u32, u32),
) -> Result<()> {
    native_pointer_selection(app, position, logical, physical, false, 1)
}
fn native_pointer_selection(
    app: &mut Application,
    position: [f32; 2],
    logical: (u32, u32),
    physical: (u32, u32),
    extend: bool,
    clicks: u8,
) -> Result<()> {
    // A press while a stroke runs means its release was missed. It only
    // ends that stroke, visibly; the press itself does nothing else.
    if app.tools.stroking() {
        app.interrupt_stroke();
        return Err(STROKE_INTERRUPTED.into());
    }
    // A press while Copy area's rectangle is dragged means its release was
    // missed: copy what it spans, as the release would have. A press on a
    // control then also does what the control does.
    if app.capture_dragging() {
        let hit = crate::viewport::physical_pixel(position, logical, physical)
            .map(|(x, y)| app.ui.hit(x, y));
        app.finish_capture()?;
        return match hit {
            Some(Hit::Control(control)) => app.control(control),
            _ => Ok(()),
        };
    }
    if !app.displayed_input_ready() {
        return Err("input waits for the current displayed frame".into());
    }
    let (px, py) = crate::viewport::physical_pixel(position, logical, physical)
        .ok_or("pointer outside physical viewport")?;
    app.refresh_ui();
    let hit = app.ui.hit(px, py);
    if app.refuse_press((px, py), &hit, clicks) {
        return Err(still_press::ROWS_MOVED.into());
    }
    // A press anywhere but the focused filter field releases its focus and
    // keeps its text; the press then does what it would do anyway.
    if app.tools.filter_focused() && hit != Hit::Control(Control::EditDraft) {
        app.tools.release_filter();
    }
    // A press anywhere but the open draft's own field and controls leaves
    // the draft. An edited one is applied, as Enter applies it, and the
    // press ends there: the frame was rebuilt, and nobody has seen it yet.
    // A refused draft stays open with its refusal. One that was not edited
    // is closed, and the press goes on.
    if app.tools.draft_text().is_some()
        && !matches!(
            hit,
            Hit::Control(Control::EditDraft | Control::ApplyDraft | Control::CancelDraft)
        )
    {
        if app.tools.draft_edited() {
            return app.control(Control::ApplyDraft);
        }
        app.tools.cancel();
    }
    match hit {
        Hit::Control(Control::EditDraft) => {
            let geometry = app
                .displayed_text
                .as_ref()
                .ok_or("no displayed text layout")?;
            if Some(geometry.revision) != app.tools.input_revision() {
                return Err("stale text layout".into());
            }
            if app.tools.is_composing() {
                return app
                    .tools
                    .cancel_preedit()
                    .map_err(|error| error.to_string());
            }
            let cursor = geometry.layout.hit([
                position[0] - geometry.origin[0],
                position[1] - geometry.origin[1],
            ]);
            let cursor = shared_pointer(&geometry.shared, position, cursor)?;
            let selection = if extend {
                tilewright_editor_ui::text_input::TextSelection {
                    anchor: geometry.snapshot.selection.anchor,
                    focus: cursor,
                }
            } else {
                tilewright_editor_ui::text_input::TextSelection::caret(cursor)
            };
            app.tools
                .set_selection(selection, geometry.revision)
                .map_err(|error| error.to_string())
        }
        // A click along the scrub row sets the clock there (ADR 0023).
        Hit::Control(Control::AnimationScrub) => {
            app.control(Control::AnimationScrub)?;
            app.scrub_playback(px)
        }
        Hit::Control(control) => app.control(control),
        Hit::World(x, y) if app.capturing() => app.begin_capture(x, y),
        Hit::World(x, y) if app.tools.portal_picking() => app.pick_portal_target(x, y),
        Hit::World(x, y) => {
            app.tools.cancel();
            if app.tools.drawing_road() {
                app.road_click(x, y)
            } else if app.tools.filling() {
                app.fill_at(x, y)
            } else if matches!(
                app.tools.mode(),
                ToolMode::Terrain | ToolMode::Zone | ToolMode::Sculpt
            ) {
                app.begin_stroke(x, y)
            } else if app.tools.mode() == ToolMode::Place && app.tools.erasing_objects() {
                app.begin_area_erase(x, y)
            } else if app.scattering() {
                app.begin_scatter_brush(x, y)
            } else if app.tools.mode() == ToolMode::Place {
                app.place_at(x, y)
            } else {
                app.click(x, y)
            }
        }
        Hit::Panel | Hit::Outside => Ok(()),
    }
}

/// Pointer motion in Terrain mode: where the pointer is over the map, and
/// with the Fill or Replace rule the hovered cell under it; none over a
/// panel or outside the window.
fn native_hover(
    app: &mut Application,
    position: [f32; 2],
    logical: (u32, u32),
    physical: (u32, u32),
) {
    let pixel = crate::viewport::physical_pixel(position, logical, physical)
        .filter(|&(x, y)| matches!(app.ui.hit(x, y), Hit::World(..)));
    app.hover_at(pixel);
}

/// A drag sample while a stroke runs. Motion without the left button means
/// the release was missed (for example outside the window): finish there.
fn native_stroke_motion(
    app: &mut Application,
    position: [f32; 2],
    held: bool,
    logical: (u32, u32),
    physical: (u32, u32),
) -> Result<()> {
    if !held {
        return app.finish_stroke();
    }
    stroke_position(app, position, logical, physical)
}

/// A drag sample while Copy area's rectangle is dragged. Motion without
/// the left button means the release was missed: copy there.
fn native_capture_motion(
    app: &mut Application,
    position: [f32; 2],
    held: bool,
    logical: (u32, u32),
    physical: (u32, u32),
) -> Result<()> {
    if !held {
        return app.finish_capture();
    }
    capture_position(app, position, logical, physical);
    Ok(())
}

/// The rectangle's far corner at a pointer position; panels and pixels
/// outside the window leave it where it was.
fn capture_position(
    app: &mut Application,
    position: [f32; 2],
    logical: (u32, u32),
    physical: (u32, u32),
) {
    if let Some(Hit::World(x, y)) =
        crate::viewport::physical_pixel(position, logical, physical).map(|(x, y)| app.ui.hit(x, y))
    {
        app.capture_sample(x, y);
    }
}

fn native_stroke_release(
    app: &mut Application,
    position: [f32; 2],
    logical: (u32, u32),
    physical: (u32, u32),
) -> Result<()> {
    // The finish outcome is what the user sees: a last-sample problem must
    // neither hide a refused stroke nor mark a prepared one as not applied.
    if let Err(error) = stroke_position(app, position, logical, physical) {
        eprintln!("{}", terminal_field(&error));
    }
    app.finish_stroke()
}

/// Panels and pixels outside the window are misses, like map background.
fn stroke_position(
    app: &mut Application,
    position: [f32; 2],
    logical: (u32, u32),
    physical: (u32, u32),
) -> Result<()> {
    match crate::viewport::physical_pixel(position, logical, physical)
        .map(|(x, y)| app.ui.hit(x, y))
    {
        Some(Hit::World(x, y)) => app.stroke_sample(x, y),
        _ => Ok(()),
    }
}

fn native_key(app: &mut Application, key: Keycode) -> Result<()> {
    if matches!(key, Keycode::Return | Keycode::KpEnter) && !app.displayed_input_ready() {
        return Err("Enter waits for the current displayed input".into());
    }
    // Text focus owns every key before global shortcuts. Unicode text arrives
    // exclusively through SDL TextInput, never by guessing keycode characters.
    if app.tools.filter_focused() {
        // The focused palette filter: Esc clears it, Enter keeps it; both
        // release focus. Every other key is text or ignored.
        return match key {
            Keycode::Return | Keycode::KpEnter => app.control(Control::ApplyDraft),
            Keycode::Escape => {
                app.tools.clear_filter();
                Ok(())
            }
            Keycode::Backspace => {
                app.tools.backspace();
                Ok(())
            }
            _ => Ok(()),
        };
    }
    if app.tools.draft_text().is_some() {
        return match key {
            Keycode::Return | Keycode::KpEnter => app.control(Control::ApplyDraft),
            Keycode::Escape => app.control(Control::CancelDraft),
            Keycode::Backspace => {
                app.tools.backspace();
                Ok(())
            }
            _ => Ok(()),
        };
    }
    if app.tools.stroking() {
        // A running stroke owns the keyboard: Escape abandons it, and other
        // world shortcuts are ignored so the gesture keeps its frame.
        if key == Keycode::Escape {
            app.interrupt_stroke();
            app.notice = Some("Brush stroke cancelled; nothing was prepared.".into());
        }
        return Ok(());
    }
    // A road being drawn owns Enter, Backspace and Esc before the global
    // keys, and fences the keys that edit otherwise.
    if app.tools.road().is_some()
        && let Some(result) = road_key(app, key)
    {
        return result;
    }
    if key == Keycode::Escape && escape_step(app) {
        return Ok(());
    }
    match key {
        Keycode::Escape if app.copy_droppable() => app.control(Control::DropCopy),
        Keycode::Z => app.action(Action::Undo),
        Keycode::Y => app.action(Action::Redo),
        Keycode::R if facing_key(app) => app.control(Control::FacingTurn),
        Keycode::R if !stamp_keys(app) => app.action(Action::Reopen),
        Keycode::Delete => app.control(Control::Delete),
        // The selected object's place in its stack, in every mode, as Del.
        Keycode::PageUp => app.control(Control::Order(StackMove::Up)),
        Keycode::PageDown => app.control(Control::Order(StackMove::Down)),
        Keycode::Home => app.control(Control::Order(StackMove::Top)),
        Keycode::End => app.control(Control::Order(StackMove::Bottom)),
        Keycode::Left if app.tools.mode() == ToolMode::Move => app.nudge([-1, 0]),
        Keycode::Right if app.tools.mode() == ToolMode::Move => app.nudge([1, 0]),
        Keycode::Up if app.tools.mode() == ToolMode::Move => app.nudge([0, -1]),
        Keycode::Down if app.tools.mode() == ToolMode::Move => app.nudge([0, 1]),
        Keycode::T => app.control(Control::Terrain),
        Keycode::P => app.control(Control::Place),
        Keycode::N => app.control(Control::Zone),
        Keycode::K => app.control(Control::Anchor),
        Keycode::O => app.control(Control::ZoneOverlay),
        Keycode::H => app.control(Control::HeightOverlay),
        Keycode::U => app.control(Control::Sculpt),
        Keycode::F if app.tools.mode() == ToolMode::Sculpt => {
            app.control(Control::SculptTool(app.tools.sculpt_tool().next()))
        }
        // Flatten sets one height, smooth has one strength, and a ramp and
        // a cliff sample both heights: the step keys do nothing for them.
        Keycode::_1 | Keycode::_8
            if app.tools.mode() == ToolMode::Sculpt && !app.tools.sculpt_tool().stepped() =>
        {
            Ok(())
        }
        Keycode::J if matches!(app.tools.mode(), ToolMode::Sculpt | ToolMode::Terrain) => {
            app.control(Control::KeepWalkable)
        }
        Keycode::I if app.cliff_chosen() => app.control(Control::CliffSide),
        Keycode::G if app.tools.mode() == ToolMode::Terrain => app.control(Control::MatchTerrain),
        Keycode::_1 if app.tools.mode() == ToolMode::Sculpt => app.control(Control::SculptStep(1)),
        Keycode::_8 if app.tools.mode() == ToolMode::Sculpt => app.control(Control::SculptStep(8)),
        Keycode::Slash | Keycode::KpDivide if app.tools.mode() == ToolMode::Place => {
            app.control(Control::PaletteFilter)
        }
        Keycode::LeftBracket if brushing(app) => app.control(Control::BrushSize(-1)),
        Keycode::RightBracket if brushing(app) => app.control(Control::BrushSize(1)),
        Keycode::B if brushing(app) => app.control(Control::BrushShape),
        Keycode::F if app.tools.mode() == ToolMode::Terrain => {
            app.control(Control::TerrainRule(app.tools.terrain_rule().next()))
        }
        Keycode::W
        | Keycode::A
        | Keycode::S
        | Keycode::D
        | Keycode::Plus
        | Keycode::Equals
        | Keycode::Minus => view_key(app, key),
        _ => stamp_key(app, key),
    }
}

/// The status line after a change was saved: its first warning, or else
/// its first note, and the key that reverses it: Z, or Y after an Undo
/// (`undone`). The details below list every note.
fn saved_status(notes: &[String], undone: bool) -> String {
    let shown = notes
        .iter()
        .find(|note| note.starts_with("Warning:"))
        .or_else(|| notes.first());
    let reverse = if undone {
        "Y redoes it."
    } else {
        "Z undoes it."
    };
    match shown {
        None => "Changes saved. Ready to edit.".into(),
        Some(note) => format!("Changes saved. {note} {reverse}"),
    }
}

/// What Esc ends before it drops a copy: an open portal step, then Copy
/// area, then a non-empty palette filter. Whether it ended one.
fn escape_step(app: &mut Application) -> bool {
    let ended = app.tools.retire_portal() || app.escape_capture() || app.tools.clear_filter();
    if ended {
        app.presented_generation = None;
    }
    ended
}

/// R and M with a stamp chosen in Place mode ([`stamp_keys`]): turn it a
/// quarter turn clockwise, flip it left to right on screen. Every other key
/// goes on to [`grade_key`].
fn stamp_key(app: &mut Application, key: Keycode) -> Result<()> {
    match key {
        Keycode::R if stamp_keys(app) => app.control(Control::StampTurn),
        Keycode::M if stamp_keys(app) => app.control(Control::StampMirror),
        Keycode::V if look_key(app) => app.control(Control::LookNext),
        // Copy area: Place mode's own key, free everywhere else.
        Keycode::C if app.tools.mode() == ToolMode::Place => app.control(Control::CopyArea),
        _ => grade_key(app, key),
    }
}

/// Whether R and M turn and mirror the chosen stamp: in Place mode with a
/// stamp chosen. Elsewhere R is Reopen and M does nothing. In a blocked
/// session (an uncertain publication) nothing can be placed, so R keeps
/// its old meaning there, Reopen (which re-inspects the source; it does not
/// unblock the session), and M does nothing, like the Turn and Mirror
/// buttons, which are disabled then.
fn stamp_keys(app: &Application) -> bool {
    app.tools.mode() == ToolMode::Place
        && app.tools.stamp_chosen()
        && app.session.status().phase != SessionPhase::Blocked
}

/// Whether R turns the next placement's facing (ADR 0022): in Place mode
/// with a prototype with a catalog `facing` chosen, and no stamp, copy or
/// Erase objects. As for stamps, R stays Reopen in a blocked session.
fn facing_key(app: &Application) -> bool {
    app.tools.mode() == ToolMode::Place
        && app.tools.facing_choice(app.session.catalog()).is_some()
        && app.session.status().phase != SessionPhase::Blocked
}

/// Whether V goes to the next look (ADR 0025): in Place mode with a
/// prototype with variants chosen, and no stamp, copy or Erase objects.
fn look_key(app: &Application) -> bool {
    app.tools.mode() == ToolMode::Place && app.tools.look_choice(app.session.world()).is_some()
}

/// Grade road's keys in Terrain mode: L levels (flattens), E evens out
/// (smooths) the last road built. Every other key does nothing.
fn grade_key(app: &mut Application, key: Keycode) -> Result<()> {
    let grade = match key {
        Keycode::L => RoadGrade::Flatten,
        Keycode::E => RoadGrade::Smooth,
        _ => return Ok(()),
    };
    if app.tools.mode() == ToolMode::Terrain {
        app.control(Control::GradeRoad(grade))
    } else {
        Ok(())
    }
}

/// Whether `control` applies while a road is drawn: those that keep the
/// road (the brush, the overlays, a terrain or palette, the road's own rule
/// row) or end it by design (a mode, another rule, a terrain or palette of
/// another grid), and a draft's own controls, which have nothing to act on
/// then (a road click ends every draft). Everything that prepares an edit or
/// opens a draft or a pick step is refused, and laid out disabled. Place
/// mode's rows (a prototype, a stamp, its turn and mirror) are refused
/// too: a road is drawn only in Terrain mode, so they are never laid out
/// then, and the Place control itself ends the road first.
fn road_allows(control: &Control) -> bool {
    matches!(
        control,
        Control::Select
            | Control::Move
            | Control::Terrain
            | Control::Place
            | Control::Zone
            | Control::Anchor
            | Control::Sculpt
            | Control::SculptTool(_)
            | Control::SculptStep(_)
            | Control::KeepWalkable
            | Control::CliffSide
            | Control::MatchTerrain
            | Control::ZoneOverlay
            | Control::HeightOverlay
            | Control::LayerList
            | Control::LayerVisibility(_)
            | Control::TurnView
            | Control::AnimationPlay
            | Control::AnimationStep
            | Control::AnimationScrub
            | Control::BrushSize(_)
            | Control::BrushShape
            | Control::TerrainRule(_)
            | Control::Palette { .. }
            | Control::ErasePalette(_)
            | Control::ScatterPalette(_)
            | Control::RoadStyle(_)
            | Control::FavouriteStar
            | Control::FavouriteRaise
            | Control::FavouriteRemove(_)
            | Control::Clear
            | Control::EditDraft
            | Control::CancelDraft
    )
}

/// The keys a road being drawn takes: Enter builds it into one change,
/// published at once, Backspace takes away its last point, Esc drops it (and does
/// nothing else). Undo, redo, reopen and delete are refused. `None` for every other key: the brush keys, F, the mode keys,
/// the overlays, pans and zooms keep their meaning.
fn road_key(app: &mut Application, key: Keycode) -> Option<Result<()>> {
    Some(match key {
        Keycode::Return | Keycode::KpEnter => app.finish_road(),
        Keycode::Backspace => app.refuse_while_paused().map(|()| {
            app.tools.pop_road_point();
            app.notice = None;
            app.view_note = None;
            app.presented_generation = None;
        }),
        Keycode::Escape => {
            app.tools.drop_road();
            app.notice = None;
            app.view_note = Some(ViewNote::RoadDropped(ROAD_DROPPED));
            app.presented_generation = None;
            Ok(())
        }
        Keycode::Z | Keycode::Y | Keycode::R | Keycode::Delete => Err(ROAD_IN_PROGRESS.into()),
        _ => return None,
    })
}

/// The inspector's line for an object's plane tile.
fn position_label(at: Option<[i64; 2]>) -> String {
    at.map_or_else(
        || "Position: not placed".into(),
        |[x, y]| format!("Position  X {x}  Y {y}"),
    )
}

/// The line above the Grade road rows for a remembered road: its first
/// point (where a flatten reads its target) first, so a narrow row cuts
/// the count, never the point.
pub(crate) fn grade_label([x, y]: [i64; 2], count: usize) -> String {
    format!(
        "Road from ({x}, {y}), {count} {}",
        if count == 1 { "cell" } else { "cells" }
    )
}

/// What to do after [`UNDRAWABLE_CHANGE`] refused a grade: its target and
/// cells are the road's, so zoom out; a flatten can be swapped for a
/// smooth, which keeps each cell nearer its neighbours.
pub(crate) fn grade_advice(grade: RoadGrade) -> &'static str {
    match grade {
        RoadGrade::Flatten => "Zoom out and grade again, or smooth the road instead.",
        RoadGrade::Smooth => "Zoom out and grade again.",
    }
}

/// A pan (WASD) or zoom (+/-) key: one step through [`Application::change_view`].
fn view_key(app: &mut Application, key: Keycode) -> Result<()> {
    if let Some(change) = match key {
        Keycode::W => Some([0.0, -1.0]),
        Keycode::A => Some([-1.0, 0.0]),
        Keycode::S => Some([0.0, 1.0]),
        Keycode::D => Some([1.0, 0.0]),
        _ => None,
    } {
        // Screen directions: in a turned view the step is turned back to
        // the plane (ADR 0022).
        let change = tilewright_editor_preview::turned_pan(app.view.rotation, change);
        return app.change_view(
            |camera| {
                camera.center[0] += change[0];
                camera.center[1] += change[1];
            },
            PAN_REFUSED,
        );
    }
    let (factor, refused) = if key == Keycode::Minus {
        (0.8, ZOOM_OUT_REFUSED)
    } else {
        (1.25, ZOOM_IN_REFUSED)
    };
    app.change_view(
        |camera| camera.zoom = (camera.zoom * factor).clamp(0.25, 8.0),
        refused,
    )
}

/// Whether the brush keys apply: Terrain mode, Zone mode with the paint
/// grant, Sculpt mode (entered only with its grant), or Place mode with
/// Erase objects or a scatter chosen.
fn brushing(app: &Application) -> bool {
    match app.tools.mode() {
        ToolMode::Terrain => !app.tools.filling(),
        ToolMode::Zone => app.session.catalog().editing().zones.paint,
        ToolMode::Sculpt => true,
        ToolMode::Place => app.tools.erasing_objects() || app.scattering(),
        _ => false,
    }
}

fn native_present(
    app: &mut Application,
    renderer: &mut WgpuRenderer,
    window: &mut sdl3::video::Window,
) -> Result<bool> {
    app.refresh_ui();
    let title = if let Some(reason) = &app.blocked {
        format!("Tilewright editing paused: {reason} | Q quit")
    } else {
        format!(
            "Tilewright {} | {} | {}",
            app.session.catalog().presentation(),
            app.session.status(),
            HELP
        )
    };
    window
        .set_title(&terminal_field(&title))
        .map_err(|error| error.to_string())?;
    let presentation = match workspace_presentation(app) {
        Ok(presentation) => presentation,
        Err(reason) => {
            app.blocked = Some(Blocked::new(BlockCause::Present, &reason));
            app.presented_generation = None;
            app.logged_present = None;
            window
                .set_title(&format!(
                    "Tilewright editing paused: {} | Q quit",
                    terminal_field(&reason)
                ))
                .map_err(|error| error.to_string())?;
            eprintln!("{}", terminal_field(&reason));
            return Ok(false);
        }
    };
    match tilewright_render_sdl3::present_existing(
        renderer,
        window,
        RenderRequest {
            scene: &presentation.scene,
            resources: presentation.resources,
        },
    ) {
        Ok(proof) => {
            app.presented_generation = Some(app.view.frame_revision);
            app.presented_text_revision = app.tools.input_revision();
            app.displayed_text = presentation.editable;
            // Once per frame generation and size: a playing view's timed
            // redraws (ADR 0023) would otherwise print about 60 lines a
            // second.
            let shown = (app.view.frame_revision, [proof.width, proof.height]);
            if app.logged_present != Some(shown) {
                app.logged_present = Some(shown);
                println!(
                    "native presented {}x{} backend={} adapter={}",
                    proof.width,
                    proof.height,
                    terminal_field(&proof.backend),
                    terminal_field(&proof.adapter_name)
                );
            }
            Ok(true)
        }
        Err(error) => {
            let reason = error.to_string();
            app.blocked = Some(Blocked::new(BlockCause::Present, &reason));
            // A recovered present logs again.
            app.logged_present = None;
            window
                .set_title(&format!(
                    "Tilewright editing paused: {} | Q quit",
                    terminal_field(&reason)
                ))
                .map_err(|error| error.to_string())?;
            eprintln!("{}", terminal_field(&reason));
            Ok(false)
        }
    }
}

/// What a road lays, for its status line: `of sand`, or `from palette
/// speckle (seed 7)`.
fn road_target_words(
    world: &tilewright_source::World,
    grid: &str,
    target: &StrokeTarget,
) -> String {
    match target {
        StrokeTarget::Scatter { palette, seed } => format!("from palette {palette} (seed {seed})"),
        StrokeTarget::Terrain(Some(proto)) => format!("of {proto}"),
        StrokeTarget::Terrain(None) => terrain_words(world, grid, None),
        _ => String::new(),
    }
}

/// What a status line adds after what a stroke, fill or road writes while
/// it matches by terrain: ` by terrain`, else nothing, so the line reads as
/// before where Match by terrain is off or does not apply.
fn by_terrain_words(by_terrain: bool) -> &'static str {
    if by_terrain { " by terrain" } else { "" }
}

/// What a terrain stroke or fill of grid `grid` writes, for its status
/// line: `with sand`; for the empty value `erasing`, or `clearing
/// overrides` on a grid transitions draw into, as its Empty row says.
fn terrain_words(world: &tilewright_source::World, grid: &str, proto: Option<&str>) -> String {
    match proto {
        Some(proto) => format!("with {proto}"),
        None if tools::is_transition_output(world, grid) => "clearing overrides".into(),
        None => "erasing".into(),
    }
}

/// What a pointer sample can change about the running gesture: a brush
/// stroke's size and cap, or a Ramp or Cliff gesture's far end. A change
/// redraws the frame.
fn stroke_shape(app: &Application) -> Option<(usize, bool, [i64; 2])> {
    app.tools
        .stroke()
        .map(|stroke| (stroke.len(), stroke.capped(), [0, 0]))
        .or_else(|| app.tools.line_stroke().map(|line| (0, false, line.to())))
        .or_else(|| {
            app.tools
                .area_erase()
                .map(|erase| (erase.len(), erase.capped(), [0, 0]))
        })
        .or_else(|| {
            app.tools
                .scatter_brush()
                .map(|brush| (brush.len(), brush.capped(), [0, 0]))
        })
}

/// The frame evidence's `sculpt_preview` member while a Ramp or Cliff
/// gesture runs: the tool, its two ends and radius, the heights it would
/// record, and either the changes or the refusal.
fn line_frame(preview: &LinePreview) -> serde_json::Value {
    let mut record = serde_json::json!({
        "from": preview.from,
        "to": preview.to,
        "radius": preview.radius,
    });
    match preview.shape {
        LineShape::Ramp {
            from_height,
            check_walkable,
        } => {
            record["tool"] = "ramp".into();
            record["from_height"] = from_height.into();
            if let Ok(to_height) = &preview.far_height {
                record["to_height"] = (*to_height).into();
            }
            // Only when checked, so every other record keeps its shape.
            if check_walkable {
                record["check_walkable"] = true.into();
            }
        }
        LineShape::Cliff { top, drop } => {
            record["tool"] = "cliff".into();
            record["top"] = top.into();
            if let Ok(bottom) = &preview.far_height {
                record["bottom"] = (*bottom).into();
            }
            record["drop"] = drop.name().into();
        }
    }
    match &preview.plan {
        Ok(changes) => {
            record["changes"] = changes.len().into();
            record["first"] = changes.iter().take(8).copied().collect::<Vec<_>>().into();
            // As for the other sculpt tools, only when some change has no
            // tile drawn.
            if !preview.undrawn.is_empty() {
                record["undrawn"] = serde_json::json!({
                    "count": preview.undrawn.len(),
                    "first": preview.undrawn.iter().take(8).copied().collect::<Vec<_>>(),
                });
            }
        }
        Err(reason) => record["refused"] = terminal_field(reason).into(),
    }
    record
}

/// The cells a running stroke's release would change, from the same
/// Session computation that prepares the release, when the stroke belongs
/// to the current frame. `None` without a stroke, or when the release would
/// be refused.
fn stroke_changes(app: &Application) -> Option<Vec<[i64; 2]>> {
    let stroke = app.tools.stroke()?;
    if stroke.generation() != app.view.frame_revision
        || app.prepared.frame_revision != app.view.frame_revision
    {
        return None;
    }
    app.stroke_plan(stroke).ok()
}

/// The live preview of the running brush stroke, drawn on the cached
/// prepared cell scene of the stroke's own frame. A terrain stroke marks
/// the cells its release would change in white. A zone stroke previews its
/// result instead: those cells in the target zone's tint at
/// [`zones::PREVIEW_ALPHA`], twice the resting overlay's opacity (the
/// default-zone row shows the plane default's tint, or no tint without a
/// default), and [`zone_overlay`] leaves those cells out, so the preview
/// replaces their resting tint rather than stacking on it. A sculpt stroke
/// marks the cells its release would change with
/// [`crate::workspace_render::sculpt_overlay`]'s ringed centre marks, above
/// all World content, which no height band or zone tint looks like.
fn stroke_overlay(app: &Application) -> Vec<tilewright_scene::Quad> {
    if app.tools.road().is_some() {
        return road_overlay(app);
    }
    if let Some(line) = app.tools.line_stroke() {
        if line.generation() != app.view.frame_revision
            || app.prepared.frame_revision != app.view.frame_revision
        {
            return Vec::new();
        }
        return match app.line_preview().map(|preview| preview.plan) {
            Some(Ok(changes)) => crate::workspace_render::sculpt_overlay(
                &app.prepared,
                &changes.into_iter().collect(),
                cell_shape(app),
            ),
            _ => Vec::new(),
        };
    }
    if app.tools.area_erase().is_some() {
        return area_erase_view::area_erase_overlay(app);
    }
    if app.tools.scatter_brush().is_some() {
        return scatter_view::scatter_overlay(app);
    }
    if app.tools.stroke().is_none() {
        return fill_overlay(app);
    }
    let (Some(stroke), Some(changes)) = (app.tools.stroke(), stroke_changes(app)) else {
        return Vec::new();
    };
    if let StrokeTarget::Heights { .. }
    | StrokeTarget::Flatten { .. }
    | StrokeTarget::Smooth { .. } = stroke.target()
    {
        return crate::workspace_render::sculpt_overlay(
            &app.prepared,
            &changes.into_iter().collect(),
            cell_shape(app),
        );
    }
    if let StrokeTarget::Zone(zone) = stroke.target() {
        let default = app
            .session
            .history()
            .document()
            .world()
            .planes()
            .get(stroke.plane())
            .and_then(|plane| plane.default_zone.clone());
        let Some(shown) = zone.clone().or(default) else {
            return Vec::new();
        };
        let tints = app.zone_tints();
        let color = zones::preview_color(
            tints
                .get(&shown)
                .copied()
                .unwrap_or_else(|| zones::preferred_tint(&shown)),
        );
        let cells = changes.into_iter().map(|at| (at, color)).collect();
        return crate::workspace_render::zone_overlay(&app.prepared, &cells);
    }
    let cells = changes
        .into_iter()
        .map(|[x, y]| SelectionKey::Cell {
            plane: stroke.plane().into(),
            layer: stroke.layer(),
            grid: stroke.grid().into(),
            x,
            y,
        })
        .collect();
    crate::workspace_render::stroke_overlay(&app.prepared, &cells)
}

/// The cells finishing the road would change, when its preview belongs to
/// the current frame; `None` when Enter would prepare nothing.
fn road_changes(app: &Application) -> Option<(RoadPreview, Vec<[i64; 2]>)> {
    if app.prepared.frame_revision != app.view.frame_revision {
        return None;
    }
    let preview = app.road_preview()?;
    let changes = preview.changes.as_ref().ok()?.clone();
    Some((preview, changes))
}

/// The road's preview: the cells finishing it would change, marked like a
/// terrain stroke's through the same overlay (a scatter road marks the
/// cells whose drawn value differs, with the seed it records).
fn road_overlay(app: &Application) -> Vec<tilewright_scene::Quad> {
    if app.tools.road_style_choice().is_some() {
        return road_style_view::styled_ground(app).map_or_else(Vec::new, |cells| {
            crate::workspace_render::stroke_overlay(&app.prepared, &cells)
        });
    }
    let Some((preview, changes)) = road_changes(app) else {
        return Vec::new();
    };
    let Ok(stroke) = &preview.stroke else {
        return Vec::new();
    };
    let cells = changes
        .into_iter()
        .map(|[x, y]| SelectionKey::Cell {
            plane: stroke.plane().into(),
            layer: stroke.layer(),
            grid: stroke.grid().into(),
            x,
            y,
        })
        .collect();
    crate::workspace_render::stroke_overlay(&app.prepared, &cells)
}

/// The road's points, each marked above all World content
/// ([`crate::workspace_render::road_point_overlay`]), whether or not
/// finishing it would change anything.
fn road_point_marks(app: &Application) -> Vec<tilewright_scene::Quad> {
    let Some(road) = app.tools.road() else {
        return Vec::new();
    };
    if app.prepared.frame_revision != app.view.frame_revision {
        return Vec::new();
    }
    crate::workspace_render::road_point_overlay(
        &app.prepared,
        &road.points().iter().copied().collect(),
        cell_shape(app),
    )
}

/// The hover preview of a fill or replace: the cells a click would change,
/// marked like a terrain stroke's, through the same overlay.
fn fill_overlay(app: &Application) -> Vec<tilewright_scene::Quad> {
    let (Some(changes), Some(preview)) = (app.fill_changes(), app.hover.preview.as_ref()) else {
        return Vec::new();
    };
    let Action::FillTerrain {
        plane, layer, grid, ..
    } = &preview.action
    else {
        return Vec::new();
    };
    let cells = changes
        .iter()
        .map(|&[x, y]| SelectionKey::Cell {
            plane: plane.clone(),
            layer: *layer,
            grid: grid.clone(),
            x,
            y,
        })
        .collect();
    crate::workspace_render::stroke_overlay(&app.prepared, &cells)
}

/// The hover preview of a stamp: the tile of every object a click would
/// put down, marked like a terrain stroke's cells through the same
/// overlay. Tiles outside the view have no prepared cell and are not
/// drawn; the status line counts them.
fn stamp_overlay(app: &Application) -> Vec<tilewright_scene::Quad> {
    let Some(preview) = app.stamp_preview() else {
        return Vec::new();
    };
    let Action::PlaceObjects { plane, layer, .. } = &preview.action else {
        return Vec::new();
    };
    let cells = preview
        .tiles
        .iter()
        .map(|&[x, y]| SelectionKey::Cell {
            plane: plane.clone(),
            layer: *layer,
            grid: preview.grid.clone(),
            x,
            y,
        })
        .collect();
    crate::workspace_render::stroke_overlay(&app.prepared, &cells)
}

/// The zone overlay: every in-view tile that has a zone, tinted with its
/// zone's tint, over the cached prepared cell scene. Empty unless zones are
/// shown (always in Zone mode; after O elsewhere). Cells a running zone
/// stroke previews are left to [`stroke_overlay`].
fn zone_overlay(app: &Application) -> Vec<tilewright_scene::Quad> {
    if !app.tools.zones_visible() || app.prepared.frame_revision != app.view.frame_revision {
        return Vec::new();
    }
    let previewed: std::collections::BTreeSet<[i64; 2]> = app
        .tools
        .stroke()
        .filter(|stroke| matches!(stroke.target(), StrokeTarget::Zone(_)))
        .and_then(|_| stroke_changes(app))
        .unwrap_or_default()
        .into_iter()
        .collect();
    let tints = app.zone_tints();
    let cells = app
        .view_zone_tiles()
        .iter()
        .filter(|(at, _)| !previewed.contains(at))
        .map(|(at, zone)| {
            let tint = tints
                .get(zone)
                .copied()
                .unwrap_or_else(|| zones::preferred_tint(zone));
            (*at, zones::tint_color(tint))
        })
        .collect();
    crate::workspace_render::zone_overlay(&app.prepared, &cells)
}

/// The height tint: every in-view tile of an existing chunk tinted by its
/// height's ramp band ([`heights::HeightRange::band`]), over the cached
/// prepared cell scene in the World's draw order, under the zone tints.
/// Empty unless the tint is shown (after H), and for a flat view.
fn height_overlay(app: &Application) -> Vec<tilewright_scene::Quad> {
    if !app.tools.heights_visible() || app.prepared.frame_revision != app.view.frame_revision {
        return Vec::new();
    }
    let (_, tints) = app.height_view();
    crate::workspace_render::zone_overlay(&app.prepared, &tints)
}

/// The height tint's slope and fall marks
/// ([`crate::workspace_render::movement_overlay`]) on the in-view tiles
/// with a blocked or fall side, above all World content. Empty unless the
/// tint is shown, and without `movement` in the profile.
fn movement_marks(app: &Application) -> Vec<tilewright_scene::Quad> {
    if !app.tools.heights_visible() || app.prepared.frame_revision != app.view.frame_revision {
        return Vec::new();
    }
    let (_, sides) = app.movement_view();
    crate::workspace_render::movement_overlay(
        &app.prepared,
        &movement::marks(&sides),
        cell_shape(app),
        app.view.rotation,
    )
}

/// The anchor and portal badges of the in-view tiles, over the cached
/// prepared cell scene: shown in Anchor mode, and wherever the zone overlay
/// shows. Anchors on other layers or out of view are listed, not drawn.
fn badge_overlay(app: &Application) -> Vec<tilewright_scene::Quad> {
    if !app.tools.badges_visible() || app.prepared.frame_revision != app.view.frame_revision {
        return Vec::new();
    }
    let facts = app.anchor_view();
    crate::workspace_render::badge_overlay(
        &app.prepared,
        &facts.anchor_tiles,
        &facts.portal_tiles,
        cell_shape(app),
    )
}

/// The shape a cell's reference art shows in the World's projection.
fn cell_shape(app: &Application) -> crate::workspace_render::CellShape {
    match app.session.world().profile().projection {
        tilewright_source::Projection::Isometric { .. } => {
            crate::workspace_render::CellShape::Diamond
        }
        tilewright_source::Projection::TopDown { .. } => crate::workspace_render::CellShape::Square,
    }
}

/// An overlay a frame may be composed with, and whether composing with it
/// leaves out the person's own overlays (the zone and height tints,
/// badges, marks and brush preview).
#[derive(Clone, Copy, Debug)]
struct ComposeCandidate<'a> {
    overlay: &'a [tilewright_scene::Quad],
    preview_omitted: bool,
    /// Whether it leaves out the ghosts of a terrain edit or a placement,
    /// keeping their marks.
    ghosts_omitted: bool,
    /// The World scene with the object a click would put down, instead of
    /// the World scene alone.
    placed: Option<&'a tilewright_scene::SceneBundle>,
}
impl<'a> ComposeCandidate<'a> {
    /// Over the World scene alone.
    const fn new(
        overlay: &'a [tilewright_scene::Quad],
        preview_omitted: bool,
        ghosts_omitted: bool,
    ) -> Self {
        Self {
            overlay,
            preview_omitted,
            ghosts_omitted,
            placed: None,
        }
    }
}

/// [`compose_candidates`] of `person` with an object a click would put down:
/// first `placed`, the World scene with it, and `over`, the person's
/// overlays for that scene.
fn placed_candidates<'a>(
    placed: &'a tilewright_scene::SceneBundle,
    over: &'a [tilewright_scene::Quad],
    person: &'a [tilewright_scene::Quad],
) -> Vec<ComposeCandidate<'a>> {
    let mut candidates = compose_candidates(person);
    candidates[0].ghosts_omitted = true;
    candidates.insert(
        0,
        ComposeCandidate {
            placed: Some(placed),
            ..ComposeCandidate::new(over, false, false)
        },
    );
    candidates
}

/// The overlays to compose a frame with, in the order they are tried: the
/// whole `overlay`, then no overlay at all. An empty overlay is the same
/// frame as the bare one, so it is not listed; the last is always the bare
/// frame.
fn compose_candidates(overlay: &[tilewright_scene::Quad]) -> Vec<ComposeCandidate<'_>> {
    let whole = ComposeCandidate::new(overlay, false, false);
    let bare = ComposeCandidate::new(&[], !overlay.is_empty(), false);
    [whole]
        .into_iter()
        .filter(|candidate| !candidate.overlay.is_empty())
        .chain([bare])
        .collect()
}

/// [`compose_candidates`] with a terrain edit's ghosts: the person's
/// overlays and the ghosts (`whole`), then the person's overlays alone
/// (`marks`, which keep the edit's marks), then no overlay at all. Without
/// ghosts, exactly [`compose_candidates`] of `marks`.
fn ghosted_candidates<'a>(
    whole: &'a [tilewright_scene::Quad],
    marks: &'a [tilewright_scene::Quad],
) -> Vec<ComposeCandidate<'a>> {
    if whole.len() == marks.len() {
        return compose_candidates(marks);
    }
    let mut candidates = vec![ComposeCandidate::new(whole, false, false)];
    if !marks.is_empty() {
        candidates.push(ComposeCandidate::new(marks, false, true));
    }
    candidates.push(ComposeCandidate::new(&[], true, false));
    candidates
}

/// `candidates` with the selection's outline: first `outlined`, the first
/// candidate's overlay with the outline in it, then `candidates`, so a frame
/// too full for everything leaves out the outline before anything else, and
/// alone. Without an outline (`outlined` empty), exactly `candidates`.
fn outlined_candidates<'a>(
    outlined: &'a [tilewright_scene::Quad],
    candidates: Vec<ComposeCandidate<'a>>,
) -> Vec<ComposeCandidate<'a>> {
    let whole = ComposeCandidate {
        placed: candidates.first().and_then(|first| first.placed),
        ..ComposeCandidate::new(outlined, false, false)
    };
    (!outlined.is_empty())
        .then_some(whole)
        .into_iter()
        .chain(candidates)
        .collect()
}

/// Compose a frame with the first of `candidates` that fits, composing each
/// at most once. `candidates` must end with the bare frame, as
/// [`compose_candidates`] builds it. A candidate before the last whose
/// overlay would take the frame past the scene limits gives way to the
/// next; any other error is returned, and so is whatever the last (bare)
/// candidate gives. Returns the presentation and whether the person's
/// overlays were left out.
#[cfg(all(test, target_os = "linux"))]
fn compose_first_fitting(
    candidates: &[ComposeCandidate<'_>],
    compose: impl FnMut(
        &ComposeCandidate<'_>,
    ) -> std::result::Result<
        crate::workspace_render::Presentation,
        crate::workspace_render::CompositionError,
    >,
) -> std::result::Result<
    (crate::workspace_render::Presentation, bool),
    crate::workspace_render::CompositionError,
> {
    compose_fitting(candidates, compose)
        .map(|(presentation, index)| (presentation, candidates[index].preview_omitted))
}

/// [`compose_first_fitting`], returning the index of the candidate that
/// was composed.
fn compose_fitting(
    candidates: &[ComposeCandidate<'_>],
    mut compose: impl FnMut(
        &ComposeCandidate<'_>,
    ) -> std::result::Result<
        crate::workspace_render::Presentation,
        crate::workspace_render::CompositionError,
    >,
) -> std::result::Result<
    (crate::workspace_render::Presentation, usize),
    crate::workspace_render::CompositionError,
> {
    debug_assert!(
        candidates
            .last()
            .is_some_and(|candidate| candidate.overlay.is_empty()),
        "the candidates end with the bare frame"
    );
    let Some((last, before)) = candidates.split_last() else {
        unreachable!("the candidates end with the bare frame");
    };
    for (index, candidate) in before.iter().enumerate() {
        match compose(candidate) {
            Err(crate::workspace_render::CompositionError::Scene(
                tilewright_scene::Error::LimitExceeded,
            )) => {}
            result => return result.map(|presentation| (presentation, index)),
        }
    }
    compose(last).map(|presentation| (presentation, before.len()))
}

/// Whether the running stroke previews heights, by marks above the World.
fn sculpting(app: &Application) -> bool {
    app.tools.line_stroke().is_some()
        || matches!(
            app.tools
                .stroke()
                .map(tilewright_editor_ui::brush::Stroke::target),
            Some(
                StrokeTarget::Heights { .. }
                    | StrokeTarget::Flatten { .. }
                    | StrokeTarget::Smooth { .. }
            )
        )
}

fn workspace_presentation(app: &mut Application) -> Result<crate::workspace_render::Presentation> {
    // Height tints, zone tints and a terrain, zone or scatter stroke
    // preview take the World's cell slots: each copy draws right after its
    // tile's terrain, and copies sharing a slot draw in the order passed
    // here, so a zone tint draws over a height tint and that preview,
    // passed last, over both. Badges and sculpt marks share one slot after the last World
    // quad, above every tile and object; the marks are passed first, so
    // the badges draw over them.
    let mut person = height_overlay(app);
    person.extend(zone_overlay(app));
    // The tint's slope and fall marks take the slot above the World first,
    // so sculpt marks, road points and badges draw over them.
    person.extend(movement_marks(app));
    let mut stroke = stroke_overlay(app);
    // A stamp's hover preview is the person's own preview too; it is only
    // in Place mode, where no stroke runs.
    stroke.extend(stamp_overlay(app));
    // So is the mark under the object a click there would put down.
    stroke.extend(look_view::place_mark(app));
    // So is Copy area's rectangle, also only in Place mode.
    stroke.extend(capture_view::capture_overlay(app));
    if sculpting(app) {
        person.append(&mut stroke);
    }
    // Road points, like sculpt marks, take the slot above the World; so do
    // a terrain edit's change and override marks, under the badges.
    let (marks, ghosts) = transition_view::transition_overlays(app);
    // A styled road's height marks are Sculpt mode's, under its points.
    person.extend(road_style_view::styled_height_marks(app));
    person.extend(road_point_marks(app));
    // Its wall marks, smaller, over the points.
    person.extend(road_style_view::styled_wall_marks(app));
    person.extend(marks);
    // The selection's outline goes here, over whatever covers it and under
    // the badges, while the frame has room for it.
    let (outline, outline_art) = app.selection_outline()?;
    let under_badges = person.len();
    person.extend(badge_overlay(app));
    person.extend(stroke);
    // The edit's ghosts take their tiles' slots in the World's draw order,
    // after every other copy in the same slot. A frame that cannot hold
    // them keeps everything else, the marks included.
    let whole: Vec<tilewright_scene::Quad> = if ghosts.is_empty() {
        Vec::new()
    } else {
        person.iter().copied().chain(ghosts).collect()
    };
    // The objects a click or a scatter's release would put down are in the
    // World scene itself, with the overlays moved to the places their
    // neighbours have there. They are only in Place mode, where no terrain edit has ghosts.
    let placed = app.preview_scene();
    let placed = placed.as_deref();
    let over = placed.map_or_else(Vec::new, |placed| placed.over(&person));
    let mut outlined = Vec::new();
    if !outline.is_empty() {
        let mut quads = if whole.is_empty() { &person } else { &whole }.clone();
        quads.splice(under_badges..under_badges, outline);
        outlined = match placed {
            Some(placed) => placed.over(&quads),
            None => quads,
        };
    }
    // The shared text field is compiled first, so the editor's frame is
    // fitted with room for its quads and its raster samples: near the
    // budget the preview gives way, as without it, instead of the frame
    // failing. The field is then composed under the editor's
    // whole limits as a backstop (`PreparedField::attach`).
    let field = prepare_shared_field(app)?;
    let candidates = outlined_candidates(
        &outlined,
        match placed {
            Some(placed) => placed_candidates(&placed.scene, &over, &person),
            None if whole.is_empty() => compose_candidates(&person),
            None => ghosted_candidates(&whole, &person),
        },
    );
    // Composes the first fitting candidate from `start` on, and gives its
    // index in `candidates`.
    let compose = |app: &mut Application, (quads, samples): (usize, u64), start: usize| {
        let limits = tilewright_scene::SceneLimits {
            maximum_quads: app.frame_limits.maximum_quads.saturating_sub(quads),
            maximum_raster_samples: app
                .frame_limits
                .maximum_raster_samples
                .saturating_sub(samples),
            ..app.frame_limits
        };
        let mut art = app.frame_art.borrow().clone();
        art.extend(outline_art.clone());
        compose_fitting(&candidates[start..], |candidate| {
            crate::workspace_render::compose_with_overlay(
                &mut app.text,
                &app.ui,
                candidate.placed.unwrap_or(&app.prepared.scene),
                loader::with_art(app.prepared.resources.clone(), art.clone()),
                candidate.overlay,
                limits,
            )
        })
        .map(|(presentation, index)| (presentation, start + index))
        .map_err(|error| error.to_string())
    };
    let reserved = shared_field_reservation(field.as_ref());
    let (mut presentation, mut fitted) = compose(app, reserved, 0)?;
    presentation.unsupported_runs += shared_field_unsupported(app, field.as_ref());
    // The toolbar's unsupported-text banner and the status line's preview
    // words follow the composed candidate; the sidebar, and the field's row
    // in it, do not. While they disagree, lay the interface out again and
    // compose again with the same field and its reservation, never going
    // back to a candidate an earlier pass gave up: longer words can push a
    // frame on to the next candidate, never back, so this ends by the bare
    // frame, and the status line always says what the frame shows.
    for _ in 0..=candidates.len() {
        let candidate = candidates[fitted];
        if app.unsupported_runs == presentation.unsupported_runs
            && app.preview_omitted == candidate.preview_omitted
            && app.transitions.ghosts_omitted == candidate.ghosts_omitted
        {
            break;
        }
        app.unsupported_runs = presentation.unsupported_runs;
        app.preview_omitted = candidate.preview_omitted;
        app.transitions.ghosts_omitted = candidate.ghosts_omitted;
        app.refresh_ui();
        (presentation, fitted) = compose(app, reserved, fitted)?;
        presentation.unsupported_runs += shared_field_unsupported(app, field.as_ref());
    }
    app.preview_omitted = candidates[fitted].preview_omitted;
    app.transitions.ghosts_omitted = candidates[fitted].ghosts_omitted;
    if let Some(field) = field {
        field.attach(&mut presentation, app.frame_limits)?;
    }
    Ok(presentation)
}

/// The unsupported-text runs the shared field draws, counted as the hint
/// counts them ([`Application::draft_missing_glyphs`]), while the field is
/// drawn: the editor's compiled interface leaves its row out.
fn shared_field_unsupported(
    app: &mut Application,
    field: Option<&crate::shared_field::PreparedField>,
) -> usize {
    match (field, app.tools.draft_snapshot()) {
        (Some(_), Some(snapshot)) => app.draft_missing_glyphs(&snapshot).unwrap_or(0),
        _ => 0,
    }
}

/// The quads and raster samples the prepared shared field adds to a frame.
fn shared_field_reservation(field: Option<&crate::shared_field::PreparedField>) -> (usize, u64) {
    field.map_or((0, 0), |field| (field.quads(), field.raster_samples()))
}

/// The shared text field compiled for the current layout, while it edits
/// the open draft and its row is laid out.
fn prepare_shared_field(
    app: &mut Application,
) -> Result<Option<crate::shared_field::PreparedField>> {
    match (app.tools.shared_draft(), app.tools.input_revision()) {
        (Some(shared), Some(revision)) => {
            app.shared_field
                .prepare(&mut app.text, shared, revision.draft, &app.ui)
        }
        _ => Ok(None),
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "tests/prototype.rs"]
mod tests;
