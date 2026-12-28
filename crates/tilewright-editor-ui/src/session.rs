// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Pure action routing. World History remains the only document/history owner.
use serde_json::{Value, json};
use std::fmt::{self, Write as _};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_preview::{
    ObjectScatter, PreviewCatalog, PreviewLimits, ReadyResources, SelectionKey, loader,
};
use tilewright_source::{VariantChoice, World};

use crate::Actor;
use crate::uid::{OsUidSource, UidSource};

mod anchor_edit;
mod carry;
pub(crate) mod look;
mod portal_edit;
pub(crate) mod refusal;
mod stack_edit;
mod zone_edit;

use refusal::refuse;
pub use refusal::{RefusalCode, SessionError};

/// A failure outside the action's input: a bug, not a refusal of it.
fn internal(error: impl fmt::Display) -> SessionError {
    SessionError::new(RefusalCode::Internal, error.to_string())
}
/// A source document that cannot be read or parsed.
fn invalid_source(error: impl fmt::Display) -> SessionError {
    SessionError::new(RefusalCode::SourceInvalid, error.to_string())
}

/// Where a portal set by [`Action::SetPortal`] leads. The plane is always
/// named here; the written portal leaves `plane` out when it is the
/// object's own plane, because the format defaults it to that plane.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PortalTarget {
    /// Anchor `anchor` of plane `plane`.
    Anchor { plane: String, anchor: String },
    /// Plane tile `at` of spatial layer `layer` in plane `plane`.
    Location {
        plane: String,
        layer: i32,
        at: [i64; 2],
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Select {
        generation: u64,
        key: SelectionKey,
    },
    ClearSelection,
    Move {
        uid: String,
        x: i64,
        y: i64,
        expected: [u8; 32],
    },
    SetField {
        uid: String,
        field: String,
        value: Value,
        expected: [u8; 32],
    },
    /// Set ground grid `grid` of plane tile `x, y` to `proto`, or erase
    /// it (`None`: no terrain) where the catalog grants erasing on `grid`
    /// (`editing.terrain[].erase`).
    Paint {
        plane: String,
        layer: i32,
        grid: String,
        x: i64,
        y: i64,
        proto: Option<String>,
        expected: [u8; 32],
    },
    /// One brush gesture: every covered cell in one `terrain.set`. With
    /// `proto` `None` it erases them, where the catalog grants erasing on
    /// `grid`; cells already empty, or of chunks that do not exist, are
    /// left out, so an erase never creates a chunk. With `by_terrain`,
    /// on the terrain layer of the profile's transitions, a stroke that
    /// writes a terrain's first prototype also leaves out the cells whose
    /// value is already of that terrain, so their variants survive
    /// ([`crate::by_terrain`]); for a variant, a value in no terrain or an
    /// erase it changes nothing.
    PaintStroke {
        plane: String,
        layer: i32,
        grid: String,
        cells: Vec<[i64; 2]>,
        proto: Option<String>,
        by_terrain: bool,
        expected: [u8; 32],
    },
    /// Fill (`contiguous`) or replace terrain from plane tile `x, y` of the
    /// active view on ground grid `grid`. The engine expands it from the
    /// committed World when it is prepared ([`crate::fill::region`]): with
    /// `contiguous`, the cells reachable from the start tile through edge
    /// neighbours that hold its value, within the view; without, every cell
    /// of the view holding that value. Those cells then go through the brush
    /// stroke's planner: one `terrain.set` setting `proto`, each
    /// cell expecting its committed value, cells already holding `proto`
    /// left out. `proto` `None` erases the region, as a stroke does. With
    /// `by_terrain`, on the terrain layer of the profile's transitions, a
    /// start cell whose value belongs to a terrain matches every cell whose
    /// value belongs to that terrain, variants included
    /// ([`crate::by_terrain`]); any other start cell matches its raw value.
    /// A fill writing a terrain's first prototype then leaves out the cells
    /// already of that terrain, as a brush stroke does.
    FillTerrain {
        plane: String,
        layer: i32,
        grid: String,
        x: i64,
        y: i64,
        proto: Option<String>,
        contiguous: bool,
        by_terrain: bool,
        expected: [u8; 32],
    },
    /// One scatter brush gesture: each covered cell of the active view on
    /// ground grid `grid` gets a value of the catalog palette `palette`
    /// (`editing.palettes`), drawn by weight for that cell from `seed`
    /// ([`crate::scatter`]), in one `terrain.set`. The palette is
    /// named, not copied: it is read from the catalog when the action is
    /// prepared. Cells whose drawn value they already hold are left out;
    /// every other cell expects its committed value.
    ScatterTerrain {
        plane: String,
        layer: i32,
        grid: String,
        cells: Vec<[i64; 2]>,
        palette: String,
        seed: u32,
        expected: [u8; 32],
    },
    /// Raise (`amount > 0`) or lower (`amount < 0`) the tile heights of the
    /// covered cells of the active view by `amount`, once each, in one
    /// `terrain.set` on the grid `height`
    /// ([`crate::sculpt::plan`]). Needs `editing.heights`: each cell
    /// becomes `clamp(height + amount, min, max)`, and cells already at the
    /// end it moves toward, or in chunks that do not exist, are left out;
    /// every other cell expects its committed height. `amount` is not 0 and
    /// at most [`crate::sculpt::MAXIMUM_AMOUNT`] either way.
    /// With `walkable`, the result is then kept walkable under the
    /// profile's movement limits ([`crate::walkable`]), and the action is
    /// refused without them; `false` is the rule alone.
    AdjustHeights {
        plane: String,
        layer: i32,
        cells: Vec<[i64; 2]>,
        amount: i32,
        walkable: bool,
        expected: [u8; 32],
    },
    /// Flatten the tile heights of the covered cells of the active view to
    /// `target`, in one `terrain.set` on the grid `height`
    /// ([`crate::sculpt::flatten_plan`]). Needs `editing.heights` holding
    /// `target`: each cell becomes `target`, wherever it was, and cells
    /// already at it, or in chunks that do not exist, are left out; every
    /// other cell expects its committed height. `target` is recorded, never
    /// sampled, and at most [`crate::sculpt::MAXIMUM_TARGET`] either way.
    /// With `walkable`, the result is then kept walkable under the
    /// profile's movement limits ([`crate::walkable`]), and the action is
    /// refused without them; `false` is the rule alone.
    FlattenHeights {
        plane: String,
        layer: i32,
        cells: Vec<[i64; 2]>,
        target: i32,
        walkable: bool,
        expected: [u8; 32],
    },
    /// Smooth the tile heights of the covered cells of the active view with
    /// smooth kernel `kernel`, in one `terrain.set` on the grid
    /// `height` ([`crate::sculpt::smooth_plan`]). Needs `editing.heights`:
    /// each cell becomes the rounded weighted mean of the committed heights
    /// of the 5 × 5 tiles centred on it, each clamped into the range
    /// ([`crate::sculpt::smoothed`]); a tile is read inside the active view
    /// and in a chunk that exists. Cells already even, or in chunks
    /// that do not exist, are left out; every other cell expects its
    /// committed height. Only [`crate::sculpt::SMOOTH_KERNEL`] exists.
    /// With `walkable`, the result is then kept walkable under the
    /// profile's movement limits ([`crate::walkable`]), and the action is
    /// refused without them; `false` is the rule alone.
    SmoothHeights {
        plane: String,
        layer: i32,
        cells: Vec<[i64; 2]>,
        kernel: u32,
        walkable: bool,
        expected: [u8; 32],
    },
    /// A ramp: an even slope from `from_height` at plane tile `from` to
    /// `to_height` at `to`, both tiles of the active view, over the
    /// corridor of `radius` around the line between them, in one
    /// `terrain.set` on the grid `height` ([`crate::ramp::plan`]). The
    /// corridor ([`crate::corridor::corridor`]) is clipped to the view and
    /// to the cells between the two ends, and leaves out cells of chunks
    /// that do not exist; each other cell gets the height of its place
    /// along the axis ([`crate::corridor::Axis`]), and cells already at it
    /// are left out;
    /// every other cell expects its committed height. Needs
    /// `editing.heights` holding both end heights, which are recorded,
    /// never sampled. With `check_walkable`, a ramp with a side edge
    /// between two of its cells steeper than the profile's
    /// `movement.max_step` is refused, never changed, as is a ramp whose
    /// cells are not 4-connected (radius 0 off an axis), and the action
    /// is refused without movement limits; `false` is the rule alone.
    RampHeights {
        plane: String,
        layer: i32,
        from: [i64; 2],
        to: [i64; 2],
        radius: u16,
        from_height: i32,
        to_height: i32,
        check_walkable: bool,
        expected: [u8; 32],
    },
    /// A cliff: two flat shelves at `top` and `bottom` on either side of
    /// the straight line from plane tile `from` to `to`, both tiles of the
    /// active view, over the corridor of `radius` around that line, in one
    /// `terrain.set` on the grid `height` ([`crate::cliff::plan`]). The
    /// cells are a ramp's with the same points and radius: the corridor
    /// ([`crate::corridor::corridor`]) clipped to the view and to the cells
    /// between the two ends, leaving out cells of chunks that do not exist.
    /// Cells on the `drop` side of the line ([`crate::cliff::Side`], seen
    /// from `from` looking toward `to` with plane y growing downward)
    /// become `bottom`; the others, those on the line included, become
    /// `top`; cells already at their height are left out, and every other
    /// cell expects its committed height. Needs `editing.heights` holding
    /// both heights, which are recorded, never sampled, with `top` above
    /// `bottom`. A cliff has no `walkable` or `check_walkable`: with the
    /// profile's movement limits, a drop of at most `max_step` is refused
    /// as a step.
    CliffHeights {
        plane: String,
        layer: i32,
        from: [i64; 2],
        to: [i64; 2],
        radius: u16,
        drop: crate::cliff::Side,
        top: i32,
        bottom: i32,
        expected: [u8; 32],
    },
    /// A styled road: the road style `style` of the catalog's
    /// `editing.road_styles`, drawn along `points` (plane tiles of the
    /// active view, 2 to [`crate::draw_road::MAXIMUM_ROAD_POINTS`], no
    /// point twice in a row) as one transaction ([`crate::draw_road::plan`]):
    /// a ground `terrain.set` on the style's grid painting the centre
    /// corridor and the bank ring beside it, and a `terrain.set` on the
    /// grid `height` grading, or carving, the centre between the heights
    /// recorded at the points. The style is named, not copied: it is read
    /// from the catalog when the action is prepared. `heights` holds one
    /// height per point when the style has heights, and is `None`
    /// otherwise; `radius` `None` is the style's; `seed` is the palette
    /// draw's when the centre or bank uses a palette, and `None`
    /// otherwise. With `check_walkable` a graded road with a side edge
    /// between two graded cells steeper than the profile's
    /// `movement.max_step` is refused, never changed; with `by_terrain`
    /// the painting keeps a cell's variant of the terrain it would paint,
    /// as a brush stroke does.
    DrawRoad {
        plane: String,
        layer: i32,
        points: Vec<[i64; 2]>,
        heights: Option<Vec<i32>>,
        style: String,
        radius: Option<u16>,
        seed: Option<u32>,
        check_walkable: bool,
        by_terrain: bool,
        expected: [u8; 32],
    },
    /// One zone brush gesture: every covered cell of the active view gets
    /// `zone`, or is emptied (`None`, the plane's default zone), in one
    /// `terrain.set` on the grid `zone`. Needs `editing.zones.paint`.
    PaintZones {
        plane: String,
        layer: i32,
        cells: Vec<[i64; 2]>,
        zone: Option<String>,
        expected: [u8; 32],
    },
    /// Delete one placed object in the active view, with its inventory, as
    /// one `object.remove`.
    Remove {
        uid: String,
        expected: [u8; 32],
    },
    /// Remove every granted top-level object on the covered cells of the
    /// active view, with its inventory, in one transaction of one
    /// `object.remove` per object ([`crate::remove_objects::plan`]):
    /// cells in order, and on each tile from the top of its stack down,
    /// each addressed by tile and stack index and expecting its prototype
    /// and uid, so objects without a uid are reached too. `protos`
    /// narrows it to those prototypes (`None`: every granted one); every
    /// prototype it names must be granted. Objects the catalog does not
    /// grant stay, and a note counts them. `skip_layers` names render
    /// layers whose objects stay too, counted in a note (`None`: none),
    /// 1 to [`crate::remove_objects::MAXIMUM_SKIP_LAYERS`] render layers of
    /// the profile, distinct and in increasing order: the desktop fills it
    /// with the layers it hides, so the recorded action says exactly what
    /// it removes (ADR 0021, E3). More than
    /// [`crate::remove_objects::MAXIMUM_REMOVED_OBJECTS`] objects refuse
    /// the whole action, never cut short.
    RemoveObjects {
        plane: String,
        layer: i32,
        cells: Vec<[i64; 2]>,
        protos: Option<Vec<String>>,
        skip_layers: Option<Vec<String>>,
        expected: [u8; 32],
    },
    /// Place one new object of a granted prototype on plane tile `x, y` of
    /// the active view, as one `object.insert` on top of the tile's
    /// stack, with a new uid and the grant's render layer and defaults.
    /// With `facing`, the prototype's catalog `facing` member (ADR 0022)
    /// must offer that value, and the new object's facing field is written
    /// with it, in the same insert, in place of any default. With `look`,
    /// the prototype must have that mix or variant (ADR 0025), and the new
    /// object names it; without, a prototype with variants picks from its
    /// mix `default`.
    Place {
        plane: String,
        layer: i32,
        x: i64,
        y: i64,
        proto: String,
        facing: Option<String>,
        look: Option<VariantChoice>,
        expected: [u8; 32],
    },
    /// Place a stamp: one new object per member of `objects`, each of a
    /// granted prototype on the plane tile at its offset from the anchor
    /// tile `x, y` of the active view, as one transaction of one
    /// `object.insert` per member, in member order, each on top of its
    /// tile's stack with a new uid and its grant's render layer and
    /// defaults, exactly as [`Action::Place`] writes one with that look,
    /// without the facing it may add. 1 to
    /// [`crate::stamp::MAXIMUM_STAMP_OBJECTS`] members; the whole stamp is
    /// refused when any member is not granted, names a look its prototype
    /// does not have or lands outside the view.
    /// The members are recorded, not named ([`crate::stamp`], ADR 0009).
    PlaceObjects {
        plane: String,
        layer: i32,
        x: i64,
        y: i64,
        objects: Vec<crate::stamp::StampObject>,
        expected: [u8; 32],
    },
    /// One object scatter gesture (ADR 0026): objects of the entries of
    /// `scatter`, spread over `cells` by its density and distance with
    /// `seed` ([`crate::scatter_objects::plan`]), as one transaction of one
    /// `object.insert` per object, by increasing x, then y, each exactly what
    /// [`Action::Place`] writes for one object with the entry's look. The
    /// cells follow the stroke rule and are tiles of the active view, and
    /// every entry's prototype is granted. The settings are recorded, not
    /// the name of a catalog scatter. More than
    /// [`crate::scatter_objects::MAXIMUM_SCATTERED_OBJECTS`] objects refuse
    /// the whole action.
    ScatterObjects {
        plane: String,
        layer: i32,
        cells: Vec<[i64; 2]>,
        scatter: ObjectScatter,
        seed: u32,
        expected: [u8; 32],
    },
    /// Set or clear the display name of zone `zone` of the active view's
    /// plane: one `set` (or `remove` when `name` is `None` or empty) on its
    /// `name` in `zones.jsonc`. Needs `editing.zones.manage`. Zone ids are
    /// fixed: this never changes `zone` itself.
    RenameZone {
        plane: String,
        zone: String,
        name: Option<String>,
        expected: [u8; 32],
    },
    /// Make `parent` the parent of zone `zone`, or make it a top-level zone
    /// (`None`). Refused for an unknown parent and for `zone` itself or one
    /// of its descendants, which would make a cycle. Needs
    /// `editing.zones.manage`.
    SetZoneParent {
        plane: String,
        zone: String,
        parent: Option<String>,
        expected: [u8; 32],
    },
    /// Add zone `zone`, with an optional display name and parent, at the end
    /// of the plane's `zones.jsonc`, creating the document when the plane
    /// has none. `zone` must be a World identifier the plane does not use
    /// yet. Needs `editing.zones.manage`.
    CreateZone {
        plane: String,
        zone: String,
        name: Option<String>,
        parent: Option<String>,
        expected: [u8; 32],
    },
    /// Delete zone `zone` from the plane's `zones.jsonc`. Refused, with the
    /// reasons, while any tile of any layer holds it, a chunk's zone palette
    /// lists it, a zone has it as parent or it is the plane's default zone.
    /// Needs `editing.zones.manage`.
    DeleteZone {
        plane: String,
        zone: String,
        expected: [u8; 32],
    },
    /// Add anchor `anchor` on plane tile `x, y` of the active view, on its
    /// spatial layer: one `insert` at the end of the plane's
    /// `anchors.jsonc`, or its `document.create` when the plane has none.
    /// `anchor` must be a World identifier the plane does not use yet.
    /// Needs `editing.anchors.edit`. Anchor ids are fixed once created.
    CreateAnchor {
        plane: String,
        anchor: String,
        x: i64,
        y: i64,
        expected: [u8; 32],
    },
    /// Move anchor `anchor`, which is on a tile of the active view, to plane
    /// tile `x, y` of the active view: one `set` of its `at` expecting the
    /// committed position. Every portal that names the anchor now leads to
    /// the new tile. Needs `editing.anchors.edit`.
    MoveAnchor {
        plane: String,
        anchor: String,
        x: i64,
        y: i64,
        expected: [u8; 32],
    },
    /// Delete anchor `anchor` of the active view's plane: one `remove` of
    /// its entry expecting its committed JSON. Refused, with the objects
    /// listed, while a portal anywhere in the world names it. Needs
    /// `editing.anchors.edit`.
    DeleteAnchor {
        plane: String,
        anchor: String,
        expected: [u8; 32],
    },
    /// Set (`Some`) or clear (`None`) the portal of placed object `uid`,
    /// which must be a top-level object of the active view whose prototype
    /// the catalog grants `portal: true`. One `set` (after an absent test
    /// when the object has none) or `remove` of its `portal` member, each
    /// expecting the committed value. The target may be anywhere; its plane
    /// and, for an anchor target, the anchor must exist.
    SetPortal {
        uid: String,
        target: Option<PortalTarget>,
        expected: [u8; 32],
    },
    /// Move placed object `uid` among the objects of its render layer and
    /// sub-layer on its tile: one transaction that removes it from its chunk's
    /// list and inserts it at its new place with its comments
    /// ([`crate::stack_order::destination`] gives the place). Refused with
    /// [`RefusalCode::ChangeNone`], saying what holds it there, when it is
    /// already at that end: an order never changes a layer or sub-layer.
    /// Needs the object's `editing.objects` grant, as a deletion does.
    Reorder {
        uid: String,
        to: crate::stack_order::StackMove,
        expected: [u8; 32],
    },
    /// Set the sub-layer of placed object `uid`: one `set` of its
    /// `sub_layer`, after an absent test when the object has none (sub-layer
    /// 0). Its place in its tile's list stays. Needs the object's
    /// `editing.objects` grant, as a deletion does.
    SetSubLayer {
        uid: String,
        sub_layer: i16,
        expected: [u8; 32],
    },
    /// Set the look of placed object `uid` (ADR 0025): the mix its place
    /// picks from, the one variant it always has, or with `None` neither,
    /// which is its prototype's mix `default`. One transaction that removes
    /// the object's `mix` or `variant` and writes the new one, each testing
    /// what is there. The prototype must have variants and the mix or
    /// variant named. Refused with [`RefusalCode::ChangeNone`] when the
    /// object already says so. Needs the object's `editing.objects` grant,
    /// as a deletion does.
    SetLook {
        uid: String,
        look: Option<VariantChoice>,
        expected: [u8; 32],
    },
    Undo,
    Redo,
    Reopen,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionPhase {
    Ready,
    Retaining,
    Publishing,
    Blocked,
}

#[derive(Clone, Debug)]
pub struct SessionStatus {
    pub phase: SessionPhase,
    pub message: String,
    pub applied: Option<bool>,
    pub durable: Option<bool>,
    pub cleaned: Option<bool>,
    pub recovery_descriptor: Option<String>,
}
impl fmt::Display for SessionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.phase, self.message)?;
        if let Some(applied) = self.applied {
            write!(
                f,
                " applied={applied} durable={:?} cleaned={:?}",
                self.durable, self.cleaned
            )?;
        }
        if let Some(record) = &self.recovery_descriptor {
            write!(f, " recovery={record}")?;
        }
        Ok(())
    }
}

/// Toolkit-canonical source spellings that replace guard values of a
/// prepared transaction, each at `(operation index, member)`.
///
/// World's `test` and `expect` compare a value's kind and its canonical
/// text, and canonical text keeps each number's spelling: `2` (an integer)
/// differs from `2.0`, `2.50` from `2.5`, `1e3` from `1000.0` and `-0` from
/// `0`. A guard built from the semantic model cannot always spell the
/// source's token, so the exact source text is spliced in instead.
struct SourceSpellings {
    /// How many operations the transaction has.
    operations: usize,
    guards: Vec<(usize, &'static str, String)>,
}
impl SourceSpellings {
    fn apply(
        &self,
        text: String,
        limits: &tilewright_jsonc::Limits,
    ) -> Result<String, SessionError> {
        let mut syntax = tilewright_jsonc::Document::parse(text, limits).map_err(spliced_budget)?;
        for (index, key, value) in &self.guards {
            let operations = syntax
                .root()
                .get("operations")
                .and_then(tilewright_jsonc::Value::as_array)
                .filter(|operations| operations.len() == self.operations)
                .ok_or_else(|| refuse(RefusalCode::Internal, "invalid transaction guard layout"))?;
            let span = operations
                .get(*index)
                .and_then(|operation| operation.get(key))
                .ok_or_else(|| refuse(RefusalCode::Internal, "missing transaction guard"))?
                .span();
            syntax = syntax
                .replace(span, value, limits)
                .map_err(spliced_budget)?;
        }
        Ok(syntax.source().into())
    }
}

/// A spliced transaction that the toolkit's syntax limits refuse: a long
/// stored value can make its one-line transaction too long. Any other
/// failure is a bug.
fn spliced_budget(error: tilewright_jsonc::Error) -> SessionError {
    use tilewright_jsonc::ErrorCode;
    match error.code {
        ErrorCode::InputTooLarge
        | ErrorCode::TooManyLines
        | ErrorCode::LineTooLong
        | ErrorCode::StringTooLong
        | ErrorCode::DepthLimit
        | ErrorCode::ValueLimit
        | ErrorCode::ArrayLimit
        | ErrorCode::ObjectLimit => SessionError::new(
            RefusalCode::InputBudget,
            format!("the transaction exceeds the toolkit's syntax budget: {error}"),
        ),
        _ => internal(error),
    }
}

/// Where an applied step came from: the edit [`Action`] that prepared it,
/// the actor in force, and, for a placement, the uid it assigned (for a
/// stamp, the uids, in member order; for a road with walls, the uids of
/// its pieces, in insertion order).
#[derive(Clone, Debug, PartialEq)]
pub struct StepOrigin {
    action: Action,
    actor: Actor,
    /// The uids the step assigned: one for a placement, one per member
    /// for a stamp, one per wall piece for a road, none otherwise.
    placed: Vec<String>,
}
impl StepOrigin {
    /// The edit action, exactly as it was dispatched.
    pub fn action(&self) -> &Action {
        &self.action
    }
    /// The actor of the session that prepared the step.
    pub fn actor(&self) -> &Actor {
        &self.actor
    }
    /// The uid an [`Action::Place`] assigned; `None` for other actions.
    pub fn placed(&self) -> Option<&str> {
        match self.action {
            Action::Place { .. } => self.placed.first().map(String::as_str),
            _ => None,
        }
    }
    /// The uids an [`Action::PlaceObjects`] assigned, one per member in
    /// member order, or an [`Action::ScatterObjects`] assigned, one per
    /// object by increasing x, then y, or an [`Action::DrawRoad`] assigned, one per wall
    /// piece in insertion order (none for a road without walls); empty for
    /// other actions.
    pub fn placed_objects(&self) -> &[String] {
        match self.action {
            Action::PlaceObjects { .. }
            | Action::ScatterObjects { .. }
            | Action::DrawRoad { .. } => &self.placed,
            _ => &[],
        }
    }
}

/// One applied step, read-only: History's undo stack entry and, when this
/// session prepared it, its origin.
#[derive(Clone, Copy, Debug)]
pub struct AppliedStep<'s> {
    /// `None` for a step that was already in the History the session was
    /// constructed with.
    pub origin: Option<&'s StepOrigin>,
    /// The sealed forward transaction exactly as published.
    pub transaction: &'s str,
    pub before: [u8; 32],
    pub after: [u8; 32],
}

/// What a prepared change will do to the undo stack when published.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)] // One at a time, never stored in a list.
enum Preparing {
    Edit(StepOrigin),
    Undo,
    Redo,
}

/// One cell a `terrain.set` changes and the value it holds before.
type TerrainChange<'w> = ([i64; 2], Option<&'w str>);
use crate::scatter::ScatterChange;

/// Why an edit is refused while the active view lies outside the catalog's
/// edit area (`editing.area`).
pub const VIEW_ONLY: &str =
    "outside the edit area: this view only shows the world; pan back to edit";

/// Why dispatch refuses everything but Reopen in a blocked session, or one
/// whose History needs a reload.
const SESSION_BLOCKED: &str = "session blocked: inspect recovery and reopen explicitly";

/// Why a session cannot prepare an edit now ([`Session::prepare_refusal`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrepareRefusal {
    /// The session is blocked, or its History needs a reload: dispatch
    /// refuses everything but Reopen.
    Blocked,
    /// Recovery information is being saved before publication.
    Retaining,
    /// The change is being saved.
    Publishing,
}
impl PrepareRefusal {
    /// The refusal in the words the editor already uses for this state:
    /// dispatch's for a blocked session and the status line's for the two
    /// saving phases.
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Blocked => SESSION_BLOCKED,
            Self::Retaining => "Saving recovery information...",
            Self::Publishing => "Saving changes...",
        }
    }
}

/// A change the engine prepared and has not published: what
/// [`Session::dispatch_checked`]'s check and [`Session::dry_run`]'s
/// inspection see.
#[derive(Clone, Copy)]
pub struct Prepared<'s> {
    /// The sealed transaction, its inverse, the files it changes and the
    /// World it would publish.
    pub change: &'s tilewright_editor_commands::Preview,
    /// The notes and warnings [`Session::notes`] gives once it is
    /// published.
    pub notes: &'s [String],
    pub catalog: &'s PreviewCatalog,
    pub resources: &'s ReadyResources,
}

/// The recovery store of a dry run, which never publishes: it retains
/// nothing, and refuses if asked.
struct DryRun;
impl RecoveryStore for DryRun {
    fn retain(&mut self, _inverse: &str) -> Result<(), String> {
        Err("a dry run retains nothing".into())
    }
}

pub struct Session {
    history: History,
    catalog: PreviewCatalog,
    resources: ReadyResources,
    selection: Option<SelectionKey>,
    generation: u64,
    status: SessionStatus,
    /// The notes and warnings of the last change a dispatch published.
    notes: Vec<String>,
    /// The actor of every transaction this session prepares.
    actor: Actor,
    /// Material for the uids of placed objects.
    uids: Box<dyn UidSource>,
    /// The uid the placement being dispatched adds; selected once it is
    /// published.
    placing: Option<String>,
    /// The uids the stamp being dispatched adds, in member order, or the
    /// road its wall pieces, in insertion order. A published stamp or road
    /// leaves the selection as it is: it holds one object.
    placing_objects: Vec<String>,
    /// The wall notes of the road being dispatched (its occupied-tile
    /// warning first), put before every other note of the change.
    road_notes: Vec<String>,
    /// The origin of every undo stack entry, in the same order; `None`
    /// for entries the History already had when the session was built.
    steps: Vec<Option<StepOrigin>>,
    /// The origin of every redo stack entry, in the same order.
    undone: Vec<Option<StepOrigin>>,
}
impl Session {
    /// A session whose transactions all carry `actor`.
    pub fn new(
        history: History,
        catalog: PreviewCatalog,
        resources: ReadyResources,
        actor: Actor,
    ) -> Self {
        let (undo, redo) = history.depths();
        Self {
            steps: vec![None; undo],
            undone: vec![None; redo],
            history,
            catalog,
            resources,
            selection: None,
            generation: 1,
            status: SessionStatus {
                phase: SessionPhase::Ready,
                message: "World workspace edits publish immediately after durable recovery".into(),
                applied: None,
                durable: None,
                cleaned: None,
                recovery_descriptor: None,
            },
            notes: Vec::new(),
            actor,
            uids: Box::new(OsUidSource),
            placing: None,
            placing_objects: Vec::new(),
            road_notes: Vec::new(),
        }
    }
    /// The actor of every transaction this session prepares.
    pub fn actor(&self) -> &Actor {
        &self.actor
    }
    /// Replace the uid source, for example with a deterministic one in tests
    /// and the scripted demonstration.
    pub fn set_uid_source(&mut self, source: Box<dyn UidSource>) {
        self.uids = source;
    }
    pub fn history(&self) -> &History {
        &self.history
    }
    /// The applied steps, oldest first: History's undo stack, each paired
    /// with the [`Action`] that prepared it. An undone step is absent; a
    /// redone step returns with its original Action. Undo and redo
    /// transactions are never steps.
    pub fn applied_steps(&self) -> impl ExactSizeIterator<Item = AppliedStep<'_>> + '_ {
        self.history
            .applied()
            .enumerate()
            .map(|(index, step)| AppliedStep {
                origin: self.steps.get(index).and_then(Option::as_ref),
                transaction: step.forward,
                before: step.before,
                after: step.after,
            })
    }
    pub fn catalog(&self) -> &PreviewCatalog {
        &self.catalog
    }
    pub fn resources(&self) -> &ReadyResources {
        &self.resources
    }
    /// Moves the active view to `bounds` on the catalog's plane and layer
    /// (the moving view window, [`PreviewCatalog::with_view_bounds`]):
    /// every later edit, grant and selection is scoped to it. A selected
    /// cell outside it is no longer selected.
    ///
    /// # Errors
    /// [`RefusalCode::InputBudget`] for bounds the cell budget refuses.
    pub fn move_view(&mut self, bounds: [i64; 4]) -> Result<(), SessionError> {
        self.catalog = self
            .catalog
            .with_view_bounds(bounds, PreviewLimits::default())
            .map_err(|e| SessionError::new(RefusalCode::InputBudget, e.to_string()))?;
        self.revalidate_selection();
        Ok(())
    }
    /// Puts back `selection` (as it was before a view move that was then
    /// refused), when it is valid in the current view.
    pub fn restore_selection(&mut self, selection: Option<SelectionKey>) {
        if selection.is_some() {
            self.selection = selection;
            self.revalidate_selection();
        }
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn selection(&self) -> Option<&SelectionKey> {
        self.selection.as_ref()
    }
    pub fn status(&self) -> &SessionStatus {
        &self.status
    }
    /// Whether an edit may be prepared: [`Self::can_prepare`], and the
    /// active view lies in the catalog's edit area. Undo and Redo need only
    /// [`Self::can_prepare`].
    pub fn can_edit(&self) -> bool {
        self.can_prepare() && self.catalog.editable()
    }
    /// Whether a new edit or history preview may be prepared. Dispatch still
    /// checks the catalog and the action author's original source revision.
    pub fn can_prepare(&self) -> bool {
        self.prepare_refusal().is_none()
    }
    /// Why no new edit or history preview may be prepared now, `None` when
    /// one may ([`Self::can_prepare`]).
    pub fn prepare_refusal(&self) -> Option<PrepareRefusal> {
        if self.status.phase == SessionPhase::Blocked || self.history.needs_reload() {
            return Some(PrepareRefusal::Blocked);
        }
        match self.status.phase {
            SessionPhase::Ready => None,
            SessionPhase::Blocked => Some(PrepareRefusal::Blocked),
            SessionPhase::Retaining => Some(PrepareRefusal::Retaining),
            SessionPhase::Publishing => Some(PrepareRefusal::Publishing),
        }
    }
    /// The World the session shows: the committed one, or, in a session
    /// blocked by an uncertain publication, the World it tried to publish.
    pub fn world(&self) -> &World {
        self.history
            .pending()
            .map_or(self.history.document().world(), |p| p.world())
    }
    /// The recovery service supplies its bounded descriptor; the UI owns no storage.
    pub fn set_recovery_descriptor(&mut self, descriptor: String) {
        self.status.recovery_descriptor = Some(if descriptor.len() <= 1024 {
            descriptor
        } else {
            descriptor.chars().take(1024).collect()
        });
    }
    /// Native camera/viewport changes invalidate earlier input frames.
    pub fn invalidate_frame(&mut self) -> Result<(), SessionError> {
        self.generation = self
            .generation
            .checked_add(1)
            .ok_or_else(|| refuse(RefusalCode::Internal, "frame generation exhausted"))?;
        Ok(())
    }
    /// The notes and warnings of the last change a dispatch published,
    /// judged against the World before it: a note for every object it
    /// adds, a warning for every object it removes that something still
    /// names, and so on. They stay until the next published edit, Undo or
    /// Redo replaces them; a selection or a refused action leaves them.
    /// They never refuse anything; Undo reverses the change.
    pub fn notes(&self) -> &[String] {
        &self.notes
    }
    fn verify_catalog(&self) -> Result<(), SessionError> {
        loader::revalidate(
            self.history.document().source(),
            &self.catalog,
            &self.resources,
            PreviewLimits::default(),
        )
        .map_err(|e| SessionError::new(RefusalCode::CatalogRefused, e.to_string()))
    }
    fn verify_revision(&self, expected: [u8; 32]) -> Result<(), SessionError> {
        if expected != self.history.document().revision() {
            return Err(refuse(RefusalCode::RevisionStale, "stale source revision"));
        }
        let current = self
            .history
            .document()
            .current_revision()
            .map_err(|e| SessionError::new(RefusalCode::SourceInvalid, e.to_string()))?;
        if current != expected {
            return Err(refuse(
                RefusalCode::SourceChanged,
                "external source change: inspect and reopen a fresh session",
            ));
        }
        Ok(())
    }
    /// Why a per-object grant refused `uid`: it does not exist, it is
    /// carried in an inventory (per-prototype grants cover placed objects
    /// only), its prototype is granted (`granted`) but it is outside the
    /// active view, or nothing grants it. Per-uid grants are not
    /// view-scoped and are checked by the caller.
    fn object_grant_refusal(
        &self,
        uid: &str,
        granted: impl FnOnce(&tilewright_editor_preview::ObjectGrant) -> bool,
    ) -> RefusalCode {
        let world = self.history.document().world();
        let (Some(object), Some(location)) = (world.object(uid), world.object_location(uid)) else {
            return RefusalCode::TargetUnknown;
        };
        if !self
            .catalog
            .editing()
            .objects
            .get(&object.proto)
            .is_some_and(granted)
        {
            RefusalCode::GrantMissing
        } else if location.path.len() != 1 {
            RefusalCode::TargetUnsupported
        } else {
            RefusalCode::ScopeOutsideView
        }
    }
    fn in_bounds(&self, x: i64, y: i64) -> bool {
        let (_, _, [min_x, min_y, w, h]) = self.catalog.view();
        x.checked_sub(min_x).is_some_and(|v| v >= 0 && v < w)
            && y.checked_sub(min_y).is_some_and(|v| v >= 0 && v < h)
    }
    /// Whether `key` names something of the shown World and view that
    /// [`Action::Select`] accepts.
    #[must_use]
    pub fn selectable(&self, key: &SelectionKey) -> bool {
        self.valid_key(key)
    }
    fn valid_key(&self, key: &SelectionKey) -> bool {
        match key {
            SelectionKey::Object { uid } => {
                let (plane, layer, _) = self.catalog.view();
                self.world().object_location(uid).is_some_and(|location| {
                    location.path.len() == 1 && location.plane == plane && location.chunk.0 == layer
                })
            }
            SelectionKey::Cell {
                plane,
                layer,
                grid,
                x,
                y,
            } => {
                let (p, l, _) = self.catalog.view();
                plane == p
                    && *layer == l
                    && self.world().profile().ground_layers.contains(grid)
                    && self.in_bounds(*x, *y)
            }
        }
    }
    fn revalidate_selection(&mut self) {
        if self
            .selection
            .as_ref()
            .is_some_and(|key| !self.valid_key(key))
        {
            self.selection = None;
        }
    }
    /// Inspect source-only details through the toolkit's bounded AST. History
    /// still verifies the complete source revision before planning.
    fn inspect_object_source<T>(
        &self,
        uid: &str,
        inspect: impl FnOnce(
            &tilewright_jsonc::Document,
            &tilewright_jsonc::Value,
        ) -> Result<T, SessionError>,
    ) -> Result<T, SessionError> {
        let document = self.history.document();
        let world = document.world();
        let location = world
            .object_location(uid)
            .ok_or_else(|| refuse(RefusalCode::TargetUnknown, "unknown UID location"))?;
        let chunk = world
            .planes()
            .get(&location.plane)
            .and_then(|plane| plane.chunks.get(&location.chunk))
            .ok_or_else(|| {
                refuse(
                    RefusalCode::SourceInvalid,
                    "missing authoritative object chunk",
                )
            })?;
        let limits = document.load_options().limits;
        let limit = u64::try_from(limits.max_input_bytes)
            .map_err(|_| refuse(RefusalCode::Internal, "source byte budget overflow"))?;
        let bytes = document
            .source()
            .read(&chunk.path, limit)
            .map_err(invalid_source)?
            .ok_or_else(|| refuse(RefusalCode::SourceInvalid, "object source chunk is missing"))?;
        let text = String::from_utf8(bytes).map_err(|_| {
            refuse(
                RefusalCode::SourceInvalid,
                "object source chunk is not UTF-8",
            )
        })?;
        let syntax = tilewright_jsonc::Document::parse(text, &limits).map_err(invalid_source)?;
        let mut object = syntax.root();
        for (depth, index) in location.path.iter().enumerate() {
            object = object
                .get(if depth == 0 { "objects" } else { "inventory" })
                .and_then(tilewright_jsonc::Value::as_array)
                .and_then(|objects| objects.get(*index))
                .ok_or_else(|| {
                    refuse(RefusalCode::SourceChanged, "object source location changed")
                })?;
        }
        if object.get("uid").and_then(tilewright_jsonc::Value::as_str) != Some(uid) {
            return Err(refuse(
                RefusalCode::SourceChanged,
                "object source UID changed",
            ));
        }
        inspect(&syntax, object)
    }
    fn coordinate_guards(
        &self,
        uid: &str,
        old_at: [u16; 2],
        at: [u16; 2],
    ) -> Result<SourceSpellings, SessionError> {
        self.inspect_object_source(uid, |syntax, object| {
            let value = object
                .get("at")
                .ok_or_else(|| refuse(RefusalCode::SourceInvalid, "missing source coordinates"))?;
            let axes = value
                .as_array()
                .filter(|axes| axes.len() == 2)
                .ok_or_else(|| refuse(RefusalCode::SourceInvalid, "invalid source coordinates"))?;
            // The fixed layout: three tests, the third testing `at`, then one
            // `set` per changed axis, each expecting that axis.
            let mut guards = vec![(2, "value", syntax.canonical(value))];
            for axis in 0..2 {
                if axes[axis].as_i64() != Some(i64::from(old_at[axis])) {
                    return Err(refuse(
                        RefusalCode::SourceChanged,
                        "source coordinates changed",
                    ));
                }
                if old_at[axis] != at[axis] {
                    guards.push((guards.len() + 2, "expect", syntax.canonical(&axes[axis])));
                }
            }
            Ok(SourceSpellings {
                operations: guards.len() + 2,
                guards,
            })
        })
    }
    /// The canonical source text of the stored `field` of object `uid`: the
    /// spelling World compares a `set`'s `expect` with.
    fn field_spelling(&self, uid: &str, field: &str) -> Result<String, SessionError> {
        self.inspect_object_source(uid, |syntax, object| {
            let value = object
                .get("fields")
                .and_then(|fields| fields.get(field))
                .ok_or_else(|| refuse(RefusalCode::SourceChanged, "source field changed"))?;
            let text = syntax.canonical(value);
            let container = matches!(
                value,
                tilewright_jsonc::Value::Array { .. } | tilewright_jsonc::Value::Object { .. }
            );
            if container && text.len() > 65536 {
                return Err(refuse(
                    RefusalCode::InputBudget,
                    "existing field exceeds semantic editing budget",
                ));
            }
            Ok(text)
        })
    }
    /// Capability-checked `terrain.set` cells, each expecting its committed
    /// value. With `skip_unchanged`, cells already holding `proto` are
    /// omitted; an erase (`proto` `None`) always omits them.
    fn terrain_cells(
        &self,
        plane: &str,
        layer: i32,
        grid: &str,
        cells: &[[i64; 2]],
        proto: Option<&str>,
        skip_unchanged: bool,
    ) -> Result<Vec<Value>, SessionError> {
        let changes = self.terrain_changes(plane, layer, grid, cells, proto, skip_unchanged)?;
        if changes.is_empty() {
            return Err(refuse(
                RefusalCode::ChangeNone,
                "erase changes no cell: the tile already has no terrain on this grid",
            ));
        }
        Ok(cell_operations(changes, proto))
    }
    /// The cells of one brush stroke that its `terrain.set` changes, each
    /// with its committed value, in stroke order. Dispatch of
    /// [`Action::PaintStroke`] and [`Session::stroke_changes`] both use this,
    /// so the live preview and the prepared transaction cannot differ.
    /// With `by_terrain` the profile's transitions must govern `grid`
    /// (refused with [`RefusalCode::InputInvalid`], after the stroke rule
    /// and before the grant), and a stroke writing a terrain's first
    /// prototype leaves out the cells already of that terrain.
    fn stroke_plan<'w>(
        &'w self,
        plane: &str,
        layer: i32,
        grid: &str,
        cells: &[[i64; 2]],
        proto: Option<&str>,
        by_terrain: bool,
    ) -> Result<Vec<TerrainChange<'w>>, SessionError> {
        stroke_cells(cells)?;
        let kept = if by_terrain {
            let transitions =
                crate::by_terrain::transitions(self.history.document().world(), grid)?;
            crate::by_terrain::kept_terrain(transitions, proto)
                .map(|terrain| (transitions, terrain))
        } else {
            None
        };
        let mut changes = self.terrain_changes(plane, layer, grid, cells, proto, true)?;
        if let Some((transitions, terrain)) = kept {
            changes.retain(|&(_, before)| {
                crate::by_terrain::terrain_of(transitions, before) != Some(terrain)
            });
        }
        if changes.is_empty() {
            return Err(refuse(
                RefusalCode::ChangeNone,
                if proto.is_some() {
                    "brush stroke changes no cell: every covered cell already has this terrain"
                } else {
                    "erase changes no cell: every covered cell already has no terrain on this grid"
                },
            ));
        }
        Ok(changes)
    }
    /// Whether a preview of an edit made for revision `expected` may be
    /// computed: the session could prepare it now, and `expected` is the
    /// committed revision.
    fn previewable(&self, expected: [u8; 32]) -> Result<(), SessionError> {
        if self.can_prepare() && !self.catalog.editable() {
            return Err(refuse(RefusalCode::ScopeOutsideView, VIEW_ONLY));
        }
        match self.prepare_refusal() {
            None => {}
            Some(PrepareRefusal::Blocked) => {
                return Err(refuse(RefusalCode::SessionBlocked, SESSION_BLOCKED));
            }
            Some(refusal) => return Err(refuse(RefusalCode::SessionBlocked, refusal.reason())),
        }
        if expected != self.history.document().revision() {
            return Err(refuse(RefusalCode::RevisionStale, "stale source revision"));
        }
        Ok(())
    }
    /// The cells a running brush stroke would change if it were released
    /// now: exactly the `at` of every cell in the `terrain.set` that
    /// dispatching its [`Action::PaintStroke`] would prepare, in the same
    /// order, computed by the same code. Covered cells that already hold the
    /// stroke's terrain are not included. It reads only the committed World
    /// in memory and prepares nothing; release still revalidates the
    /// catalog and reloads the source, and an external change found then
    /// refuses the whole stroke. An error means the release would be
    /// refused too, including a stroke that changes no cell. A height
    /// stroke's cells are [`crate::sculpt::plan`]'s, which its
    /// [`Action::AdjustHeights`] dispatch prepares, a flatten stroke's
    /// [`crate::sculpt::flatten_plan`]'s and a smooth stroke's
    /// [`crate::sculpt::smooth_plan`]'s.
    pub fn stroke_changes(
        &self,
        stroke: &crate::brush::Stroke,
    ) -> Result<Vec<[i64; 2]>, SessionError> {
        self.previewable(stroke.expected())?;
        let cells: Vec<[i64; 2]> = stroke.cells().collect();
        let changes = match stroke.target() {
            crate::brush::StrokeTarget::Terrain(proto) => self.stroke_plan(
                stroke.plane(),
                stroke.layer(),
                stroke.grid(),
                &cells,
                proto.as_deref(),
                stroke.by_terrain(),
            )?,
            crate::brush::StrokeTarget::Zone(zone) => {
                self.zone_plan(stroke.plane(), stroke.layer(), &cells, zone.as_deref())?
            }
            crate::brush::StrokeTarget::Scatter { palette, seed } => self
                .scatter_plan(
                    stroke.plane(),
                    stroke.layer(),
                    stroke.grid(),
                    &cells,
                    palette,
                    *seed,
                )?
                .into_iter()
                .map(|(at, before, _)| (at, before))
                .collect(),
            crate::brush::StrokeTarget::Heights { amount } => {
                return Ok(crate::sculpt::plan(
                    self.history.document().world(),
                    &self.catalog,
                    stroke.plane(),
                    stroke.layer(),
                    &cells,
                    *amount,
                    stroke.walkable(),
                )?
                .into_iter()
                .map(|(at, _, _)| at)
                .collect());
            }
            crate::brush::StrokeTarget::Flatten { target } => {
                return Ok(crate::sculpt::flatten_plan(
                    self.history.document().world(),
                    &self.catalog,
                    stroke.plane(),
                    stroke.layer(),
                    &cells,
                    *target,
                    stroke.walkable(),
                )?
                .into_iter()
                .map(|(at, _, _)| at)
                .collect());
            }
            crate::brush::StrokeTarget::Smooth { kernel } => {
                return Ok(crate::sculpt::smooth_plan(
                    self.history.document().world(),
                    &self.catalog,
                    stroke.plane(),
                    stroke.layer(),
                    &cells,
                    *kernel,
                    stroke.walkable(),
                )?
                .0
                .into_iter()
                .map(|(at, _, _)| at)
                .collect());
            }
        };
        Ok(changes.into_iter().map(|(at, _)| at).collect())
    }
    /// The cells a ramp would change if it were dispatched now, each with
    /// its height before and after: exactly the cells of the `terrain.set`
    /// that dispatching its [`Action::RampHeights`] would prepare, in the
    /// same order, computed by the same code ([`crate::ramp::plan`]). It
    /// reads only the committed World in memory and prepares nothing. An
    /// error means the dispatch would be refused too, including a ramp
    /// that changes no cell, a stale `expected` and a view outside the
    /// edit area.
    ///
    /// # Errors
    /// As a dispatch of the ramp would refuse it before publication.
    pub fn ramp_changes(
        &self,
        plane: &str,
        layer: i32,
        ramp: &crate::ramp::Ramp,
        check_walkable: bool,
        expected: [u8; 32],
    ) -> Result<Vec<crate::sculpt::HeightChange>, SessionError> {
        self.previewable(expected)?;
        crate::ramp::plan(
            self.history.document().world(),
            &self.catalog,
            plane,
            layer,
            ramp,
            check_walkable,
        )
    }
    /// The cells a cliff would change if it were dispatched now, each with
    /// its height before and after: exactly the cells of the `terrain.set`
    /// that dispatching its [`Action::CliffHeights`] would prepare, in the
    /// same order, computed by the same code ([`crate::cliff::plan`]). It
    /// reads only the committed World in memory and prepares nothing. An
    /// error means the dispatch would be refused too, including a cliff
    /// that changes no cell, a step, a stale `expected` and a view outside
    /// the edit area.
    ///
    /// # Errors
    /// As a dispatch of the cliff would refuse it before publication.
    pub fn cliff_changes(
        &self,
        plane: &str,
        layer: i32,
        cliff: &crate::cliff::Cliff,
        expected: [u8; 32],
    ) -> Result<Vec<crate::sculpt::HeightChange>, SessionError> {
        self.previewable(expected)?;
        crate::cliff::plan(
            self.history.document().world(),
            &self.catalog,
            plane,
            layer,
            cliff,
        )
    }
    /// What a styled road would change if it were dispatched now: exactly
    /// the cells of the ground and `height` `terrain.set`s that
    /// dispatching its [`Action::DrawRoad`] would prepare, the wall pieces
    /// it would insert (tile, mask and prototype; their uids are drawn
    /// only when it is dispatched) and the existing pieces at or beside its ends
    /// it would re-orient, in the same order, with how many wall tiles it
    /// skips and how many pieces land on occupied tiles, computed by the
    /// same code ([`crate::draw_road::plan`]). It
    /// reads only the committed World in memory and prepares nothing. The
    /// desktop previews a road being drawn by passing the points clicked
    /// so far. An error means the dispatch would be
    /// refused too, including a road that changes nothing, a stale
    /// `expected` and a view outside the edit area.
    ///
    /// # Errors
    /// As a dispatch of the road would refuse it before publication.
    pub fn draw_road_changes(
        &self,
        plane: &str,
        layer: i32,
        road: &crate::draw_road::StyledRoad,
        expected: [u8; 32],
    ) -> Result<crate::draw_road::RoadPlan<'_>, SessionError> {
        self.previewable(expected)?;
        crate::draw_road::plan(
            self.history.document().world(),
            &self.catalog,
            plane,
            layer,
            road,
        )
    }
    /// The objects an area removal would remove if it were dispatched now,
    /// in the order of its `object.remove` operations, with the count of
    /// objects on the covered tiles the catalog does not grant: exactly
    /// what dispatching its [`Action::RemoveObjects`] would prepare,
    /// computed by the same code ([`crate::remove_objects::plan`]). It
    /// reads only the committed World in memory and prepares nothing. An
    /// error means the dispatch would be refused too, including a removal
    /// that removes nothing, one over the cap, a stale `expected` and a
    /// view outside the edit area.
    ///
    /// # Errors
    /// As a dispatch of the removal would refuse it before publication.
    pub fn remove_objects_changes(
        &self,
        plane: &str,
        layer: i32,
        cells: &[[i64; 2]],
        (protos, skip_layers): (Option<&[String]>, Option<&[String]>),
        expected: [u8; 32],
    ) -> Result<crate::remove_objects::RemovalPlan, SessionError> {
        self.previewable(expected)?;
        crate::remove_objects::plan(
            self.history.document().world(),
            &self.catalog,
            plane,
            layer,
            cells,
            (protos, skip_layers),
        )
    }
    /// The cells of one scatter stroke that its `terrain.set` changes, each
    /// with its committed value and the value [`crate::scatter::value`]
    /// draws for it, in stroke order. Dispatch of [`Action::ScatterTerrain`]
    /// and [`Session::stroke_changes`] both use this. Refused like a brush
    /// stroke (cells, grant, view, grid), and with
    /// [`RefusalCode::GrantMissing`] when the catalog has no palette of
    /// that name for `grid`.
    fn scatter_plan<'w>(
        &'w self,
        plane: &str,
        layer: i32,
        grid: &str,
        cells: &[[i64; 2]],
        palette: &str,
        seed: u32,
    ) -> Result<Vec<ScatterChange<'w>>, SessionError> {
        crate::scatter::plan(
            self.history.document().world(),
            &self.catalog,
            plane,
            layer,
            grid,
            cells,
            palette,
            seed,
        )
    }
    /// What dispatching an [`Action::ScatterObjects`] would place, computed
    /// by the same code ([`crate::scatter_objects::plan`]). It reads only
    /// the committed World in memory and prepares nothing.
    ///
    /// # Errors
    /// As a dispatch would refuse it before publication.
    pub fn scatter_objects_plan(
        &self,
        plane: &str,
        layer: i32,
        cells: &[[i64; 2]],
        scatter: &ObjectScatter,
        seed: u32,
        expected: [u8; 32],
    ) -> Result<crate::scatter_objects::ScatterPlan, SessionError> {
        self.previewable(expected)?;
        crate::scatter_objects::plan(
            self.history.document().world(),
            &self.catalog,
            plane,
            layer,
            cells,
            scatter,
            seed,
        )
    }
    /// A fresh scatter seed from the session's uid source: the operating
    /// system's random source, or the deterministic source tests and the
    /// scripted demonstration inject. The desktop draws one when a scatter
    /// stroke begins; the seed is then part of the recorded action.
    ///
    /// # Errors
    /// [`RefusalCode::UidUnavailable`] when the source fails.
    pub fn draw_seed(&mut self) -> Result<u32, SessionError> {
        let mut bytes = [0; 16];
        self.uids
            .fill(&mut bytes)
            .map_err(|error| SessionError::new(RefusalCode::UidUnavailable, error.0))?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
    /// The cells a fill from `at` changes, each with its committed value,
    /// in increasing order of x, then y. Dispatch of
    /// [`Action::FillTerrain`] and [`Session::fill_changes`] both use this.
    /// The start cell is checked first exactly as a one-cell paint is
    /// (grant, then view), so a fill is refused with the same codes; then
    /// the region ([`crate::fill::region`], from the committed World) goes
    /// through the stroke rule and the stroke planner. With `by_terrain`
    /// the profile's transitions must govern `grid` (refused with
    /// [`RefusalCode::InputInvalid`] before the start cell is checked), the
    /// region matches by terrain ([`crate::fill::matched_region`]), and a
    /// fill writing a terrain's first prototype leaves out the cells
    /// already of that terrain, as a brush stroke does.
    #[allow(clippy::too_many_arguments)]
    fn fill_plan<'w>(
        &'w self,
        plane: &str,
        layer: i32,
        grid: &str,
        at: [i64; 2],
        proto: Option<&str>,
        contiguous: bool,
        by_terrain: bool,
    ) -> Result<Vec<TerrainChange<'w>>, SessionError> {
        let world = self.history.document().world();
        let transitions = if by_terrain {
            Some(crate::by_terrain::transitions(world, grid)?)
        } else {
            None
        };
        self.terrain_changes(plane, layer, grid, &[at], proto, false)?;
        let region = crate::fill::matched_region(
            world,
            &self.catalog,
            plane,
            layer,
            grid,
            at,
            contiguous,
            transitions,
        )?;
        // A view holds at most the stroke cap's cells, so this cannot
        // refuse a region of a view the catalog loaded; it is checked, not
        // assumed.
        stroke_cells(&region.cells)?;
        let kept = transitions.and_then(|transitions| {
            crate::by_terrain::kept_terrain(transitions, proto)
                .map(|terrain| (transitions, terrain))
        });
        let mut changes = self.terrain_changes(plane, layer, grid, &region.cells, proto, true)?;
        if let Some((transitions, terrain)) = kept {
            changes.retain(|&(_, before)| {
                crate::by_terrain::terrain_of(transitions, before) != Some(terrain)
            });
        }
        if changes.is_empty() {
            return Err(refuse(
                RefusalCode::ChangeNone,
                if kept.is_some() {
                    "fill changes no cell: matching by terrain, every cell of the region already holds this terrain (its first prototype or a variant)"
                } else if proto.is_some() {
                    "fill changes no cell: the region already has this terrain"
                } else {
                    "erase changes no cell: the region already has no terrain on this grid"
                },
            ));
        }
        Ok(changes)
    }
    /// The cells dispatching `fill`, an [`Action::FillTerrain`], would
    /// change now: exactly the `at` of every cell of the `terrain.set` it
    /// would prepare, in the same order, computed by the same code. Like
    /// [`Session::stroke_changes`] it reads only the committed World in
    /// memory and prepares nothing; dispatch still revalidates the catalog
    /// and reloads the source. An error means dispatch would be refused
    /// too, including a fill that changes no cell. Any other action is
    /// refused with [`RefusalCode::InputInvalid`].
    pub fn fill_changes(&self, fill: &Action) -> Result<Vec<[i64; 2]>, SessionError> {
        let Action::FillTerrain {
            plane,
            layer,
            grid,
            x,
            y,
            proto,
            contiguous,
            by_terrain,
            expected,
        } = fill
        else {
            return Err(refuse(RefusalCode::InputInvalid, "not a fill action"));
        };
        self.previewable(*expected)?;
        let changes = self.fill_plan(
            plane,
            *layer,
            grid,
            [*x, *y],
            proto.as_deref(),
            *contiguous,
            *by_terrain,
        )?;
        Ok(changes.into_iter().map(|(at, _)| at).collect())
    }
    /// The cells of one zone stroke whose `zone` cell `zone` changes, each
    /// with its committed cell value (`None` for an empty cell), in stroke
    /// order. Dispatch of [`Action::PaintZones`] and
    /// [`Session::stroke_changes`] both use this. Cells are compared by their
    /// own value, not the zone they display: painting the default zone into
    /// an empty cell writes it explicitly, and so is a change. Cells of
    /// chunks that do not exist are skipped; a stroke left with no change is
    /// refused.
    fn zone_plan<'w>(
        &'w self,
        plane: &str,
        layer: i32,
        cells: &[[i64; 2]],
        zone: Option<&str>,
    ) -> Result<Vec<TerrainChange<'w>>, SessionError> {
        stroke_cells(cells)?;
        if !self.catalog.editing().zones.paint {
            return Err(refuse(
                RefusalCode::GrantMissing,
                "zone painting refused: the catalog does not grant editing.zones.paint",
            ));
        }
        let (p, l, _) = self.catalog.view();
        if plane != p || layer != l || !cells.iter().all(|&[x, y]| self.in_bounds(x, y)) {
            return Err(refuse(
                RefusalCode::ScopeOutsideView,
                "zone painting is limited to the active view",
            ));
        }
        let world = self.history.document().world();
        let plane = world
            .planes()
            .get(plane)
            .ok_or_else(|| refuse(RefusalCode::TargetUnknown, "unknown plane"))?;
        if let Some(zone) = zone
            && !plane.zones.contains_key(zone)
        {
            return Err(refuse(
                RefusalCode::TargetUnknown,
                "unknown zone: it is not in this plane's zones.jsonc",
            ));
        }
        if !cells
            .iter()
            .any(|&[x, y]| crate::zones::chunk_exists(plane, layer, x, y))
        {
            return Err(refuse(
                RefusalCode::ChangeNone,
                "zone stroke changes no cell: the covered tiles are in map chunks that do not exist",
            ));
        }
        let changes: Vec<TerrainChange<'w>> = cells
            .iter()
            // A tile whose chunk does not exist is left out like a tile
            // outside the view: painting it would create a chunk document
            // that holds only a zone grid.
            .filter(|&&[x, y]| crate::zones::chunk_exists(plane, layer, x, y))
            .filter_map(|&[x, y]| {
                let before = crate::zones::cell_zone(plane, layer, x, y);
                (before != zone).then_some(([x, y], before))
            })
            .collect();
        if changes.is_empty() {
            return Err(refuse(
                RefusalCode::ChangeNone,
                "zone stroke changes no cell: every covered cell already has this zone",
            ));
        }
        Ok(changes)
    }
    fn terrain_changes<'w>(
        &'w self,
        plane: &str,
        layer: i32,
        grid: &str,
        cells: &[[i64; 2]],
        proto: Option<&str>,
        skip_unchanged: bool,
    ) -> Result<Vec<TerrainChange<'w>>, SessionError> {
        let (p, l, _) = self.catalog.view();
        let in_view = plane == p && layer == l && cells.iter().all(|&[x, y]| self.in_bounds(x, y));
        let editing = self.catalog.editing();
        // Writing a value needs it in the grid's `values`; writing the empty
        // value needs the grid's own `erase` flag (ADR 0014).
        let granted = match proto {
            Some(proto) => editing
                .terrain
                .get(grid)
                .is_some_and(|values| values.contains(proto)),
            None => editing.terrain_erase.contains(grid),
        };
        if proto.is_none() && !granted {
            return Err(refuse(
                RefusalCode::GrantMissing,
                "erase refused: the catalog does not grant erase on this grid (editing.terrain erase)",
            ));
        }
        if !in_view || !granted {
            let code = if granted {
                RefusalCode::ScopeOutsideView
            } else {
                RefusalCode::GrantMissing
            };
            return Err(refuse(code, "terrain capability or bounds refused"));
        }
        let world = self.history.document().world();
        let index = world
            .profile()
            .ground_layers
            .iter()
            .position(|g| g == grid)
            .ok_or_else(|| refuse(RefusalCode::TargetUnknown, "unknown ground grid"))?;
        let mut changes = Vec::new();
        for &cell in cells {
            let before = crate::fill::ground_value(world, plane, layer, index, cell)?;
            // An erase always leaves out cells with no terrain, so it
            // never writes into, and so never creates, a chunk.
            if (skip_unchanged || proto.is_none()) && before == proto {
                continue;
            }
            changes.push((cell, before));
        }
        Ok(changes)
    }
    fn prepare(&mut self, expected: [u8; 32], op: &Value) -> Result<(), SessionError> {
        self.prepare_operations(expected, std::slice::from_ref(op))
    }
    fn prepare_operations(
        &mut self,
        expected: [u8; 32],
        operations: &[Value],
    ) -> Result<(), SessionError> {
        self.prepare_guarded_operations(expected, operations, None)
    }
    fn prepare_guarded_operations(
        &mut self,
        expected: [u8; 32],
        operations: &[Value],
        spellings: Option<&SourceSpellings>,
    ) -> Result<(), SessionError> {
        self.verify_revision(expected)?;
        let text = json!({"format":"tilewright.transaction/1","title":"Editor semantic action","actor":self.actor.as_str(),"operations":operations}).to_string();
        let text = if let Some(spellings) = spellings {
            spellings.apply(text, &self.history.document().load_options().limits)?
        } else {
            text
        };
        // History seals the complete consulted file base and enforces full World revision.
        self.history
            .prepare(expected, "editor:action", &text)
            .map_err(|e| SessionError::history(&e))?;
        self.invalidate_frame()
    }
    /// Dispatches `action`. An edit, Undo or Redo that the engine accepts
    /// is prepared as one World transaction and published in the same
    /// call, after its inverse is retained in `recovery`; a refused one
    /// leaves the World as it was. Only an uncertain publication leaves
    /// anything behind: it blocks the session ([`SessionPhase::Blocked`])
    /// and keeps the change it tried to publish for inspection.
    ///
    /// # Errors
    /// The refusal, with its stable [`RefusalCode`].
    pub fn dispatch(
        &mut self,
        action: Action,
        recovery: &mut impl RecoveryStore,
    ) -> Result<(), SessionError> {
        self.dispatch_checked(action, recovery, |_| Ok(()))
    }
    /// [`Self::dispatch`], with `check` run on the [`Prepared`] change
    /// after it is prepared and before anything is retained or published.
    /// A refusal from `check` refuses the action and publishes nothing: the
    /// desktop refuses a change it cannot draw at its view this way.
    ///
    /// # Errors
    /// The refusal, the engine's or `check`'s.
    pub fn dispatch_checked(
        &mut self,
        action: Action,
        recovery: &mut impl RecoveryStore,
        check: impl FnOnce(&Prepared<'_>) -> Result<(), SessionError>,
    ) -> Result<(), SessionError> {
        self.run(action, recovery, check, false)
    }
    /// Prepares `action`, an edit, Undo or Redo, exactly as
    /// [`Self::dispatch`] would, refuses it as dispatch would before
    /// publishing (an edit that changes nothing is change.none), hands the
    /// [`Prepared`] change to `inspect` and drops it: nothing is retained
    /// or published, and the World, History, selection, status and notes
    /// stay as they were. Two things move as in a dispatch: a placement
    /// draws its uids, so the next draws differ, and the frame generation
    /// is bumped, so selections of an earlier frame are stale. For tests
    /// and tools that want to see what an action would do.
    ///
    /// # Errors
    /// The engine's refusal of `action`, which `inspect` then never sees;
    /// [`RefusalCode::InputInvalid`] for an action that prepares nothing.
    pub fn dry_run<T>(
        &mut self,
        action: Action,
        inspect: impl FnOnce(&Prepared<'_>) -> T,
    ) -> Result<T, SessionError> {
        if !is_edit(&action) && !matches!(action, Action::Undo | Action::Redo) {
            return Err(refuse(
                RefusalCode::InputInvalid,
                "a dry run takes an edit, Undo or Redo",
            ));
        }
        let mut seen = None;
        let result = self.run(
            action,
            &mut DryRun,
            |prepared| {
                seen = Some(inspect(prepared));
                Err(refuse(
                    RefusalCode::Internal,
                    "dry run: nothing is published",
                ))
            },
            true,
        );
        match (seen, result) {
            (Some(seen), _) => Ok(seen),
            (None, Err(error)) => Err(error),
            (None, Ok(())) => Err(refuse(RefusalCode::Internal, "dry run prepared nothing")),
        }
    }
    fn run(
        &mut self,
        action: Action,
        recovery: &mut impl RecoveryStore,
        check: impl FnOnce(&Prepared<'_>) -> Result<(), SessionError>,
        dry: bool,
    ) -> Result<(), SessionError> {
        let mut preparing = match &action {
            Action::Undo => Some(Preparing::Undo),
            Action::Redo => Some(Preparing::Redo),
            action if is_edit(action) => Some(Preparing::Edit(StepOrigin {
                action: action.clone(),
                actor: self.actor.clone(),
                placed: Vec::new(),
            })),
            _ => None,
        };
        let depths = self.history.depths();
        let status = dry.then(|| self.status.clone());
        let mut result = self.dispatch_inner(action);
        if result.is_ok() && self.history.pending().is_some() {
            if let Some(Preparing::Edit(origin)) = &mut preparing {
                origin.placed = self
                    .placing
                    .iter()
                    .chain(&self.placing_objects)
                    .cloned()
                    .collect();
            }
            let notes = self.change_notes(preparing.as_ref());
            // An edit that would change no file publishes nothing and adds
            // no step, so it is refused as such, before any check.
            let unchanged = matches!(preparing, Some(Preparing::Edit(_)))
                && self
                    .history
                    .pending()
                    .is_some_and(|change| change.changed().next().is_none());
            result = if unchanged {
                Err(refuse(RefusalCode::ChangeNone, "the edit changes nothing"))
            } else {
                self.history
                    .pending()
                    .map_or(Ok(()), |change| {
                        check(&Prepared {
                            change,
                            notes: &notes,
                            catalog: &self.catalog,
                            resources: &self.resources,
                        })
                    })
                    .and_then(|()| self.publish(recovery))
            };
            if result.is_ok() {
                self.notes = notes;
            }
        }
        // Nothing that was not published stays prepared. History keeps the
        // change of an uncertain publication, which blocks the session.
        if self.history.pending().is_some() && !self.history.needs_reload() {
            self.history.cancel();
            self.revalidate_selection();
            self.invalidate_frame()?;
        }
        self.track_steps(depths, preparing);
        self.placing = None;
        self.placing_objects.clear();
        self.road_notes.clear();
        if let Some(status) = status {
            self.status = status;
        } else if let Err(error) = &result {
            self.status.message = error.to_string();
            if self.status.phase != SessionPhase::Blocked {
                self.status.phase = if self.history.needs_reload() {
                    SessionPhase::Blocked
                } else {
                    SessionPhase::Ready
                };
            }
        }
        result
    }
    /// Keep [`Session::applied_steps`] paired with History's stacks:
    /// `before` are the depths before the dispatch, `preparing` what the
    /// dispatched action prepared. A publication moves exactly one entry;
    /// anything else (which History never does), or stacks of other
    /// lengths than History's, drops the pairing of every entry rather than
    /// guess.
    fn track_steps(&mut self, before: (usize, usize), preparing: Option<Preparing>) {
        let after = self.history.depths();
        if after != before {
            match preparing {
                Some(Preparing::Edit(origin)) if after == (before.0 + 1, 0) => {
                    self.steps.push(Some(origin));
                    self.undone.clear();
                }
                Some(Preparing::Undo)
                    if Some(after) == before.0.checked_sub(1).map(|undo| (undo, before.1 + 1)) =>
                {
                    let origin = self.steps.pop().flatten();
                    self.undone.push(origin);
                }
                Some(Preparing::Redo)
                    if Some(after) == before.1.checked_sub(1).map(|redo| (before.0 + 1, redo)) =>
                {
                    let origin = self.undone.pop().flatten();
                    self.steps.push(origin);
                }
                // Unreachable with today's History; kept so a change there
                // drops the pairing rather than misattribute a step.
                _ => self.forget_origins(),
            }
        }
        // Unreachable with today's History, as above: a length mismatch
        // means the pairing can no longer be trusted.
        if (self.steps.len(), self.undone.len()) != after {
            self.forget_origins();
        }
    }
    /// Drop the pairing of every stack entry with its origin.
    fn forget_origins(&mut self) {
        let (undo, redo) = self.history.depths();
        self.steps = vec![None; undo];
        self.undone = vec![None; redo];
    }
    /// The notes and warnings of the prepared change, judged against the
    /// committed World; `preparing` is what prepared it.
    fn change_notes(&self, preparing: Option<&Preparing>) -> Vec<String> {
        let Some(pending) = self.history.pending() else {
            return Vec::new();
        };
        let committed = self.history.document().world();
        // A stamp's occupied tiles first, so that a long list of insertion
        // notes never hides it.
        let mut lines: Vec<String> = match preparing {
            Some(Preparing::Edit(origin)) => match origin.action() {
                Action::PlaceObjects {
                    plane,
                    layer,
                    x,
                    y,
                    objects,
                    ..
                } => crate::stamp::occupied_warning(committed, plane, *layer, [*x, *y], objects)
                    .into_iter()
                    .collect(),
                // A scatter's summary first, for the same reason.
                Action::ScatterObjects {
                    plane,
                    layer,
                    cells,
                    scatter,
                    seed,
                    ..
                } => crate::scatter_objects::plan(
                    committed,
                    &self.catalog,
                    plane,
                    *layer,
                    cells,
                    scatter,
                    *seed,
                )
                .map(|plan| crate::scatter_objects::note(scatter, cells.len(), &plan))
                .into_iter()
                .collect(),
                // An area removal's summary first, for the same reason.
                Action::RemoveObjects {
                    plane,
                    layer,
                    cells,
                    protos,
                    skip_layers,
                    ..
                } => crate::remove_objects::plan(
                    committed,
                    &self.catalog,
                    plane,
                    *layer,
                    cells,
                    (protos.as_deref(), skip_layers.as_deref()),
                )
                .map(|found| crate::remove_objects::notes(committed, plane, *layer, &found))
                .unwrap_or_default(),
                // A road's wall notes first, as a stamp's warning.
                Action::DrawRoad { .. } => self.road_notes.clone(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        if let Some(Preparing::Edit(origin)) = preparing {
            lines.extend(crate::walkable::note(
                committed,
                &self.catalog,
                origin.action(),
            ));
            lines.extend(crate::erase::notes(
                committed,
                pending.world(),
                &self.catalog,
                origin.action(),
            ));
        }
        lines.extend(crate::insertion::notes(committed, pending.sealed()));
        lines.extend(crate::zones::notes(committed, pending.sealed()));
        lines.extend(crate::zones::definition_notes(committed, pending.world()));
        lines.extend(crate::anchors::notes(
            committed,
            self.history.document().references(),
            pending.world(),
        ));
        lines.extend(crate::portals::notes(
            committed,
            pending.world(),
            &self.catalog,
        ));
        lines.extend(crate::removal::warnings(committed, pending.sealed()));
        lines
    }
    #[allow(clippy::too_many_lines)]
    fn dispatch_inner(&mut self, action: Action) -> Result<(), SessionError> {
        if matches!(action, Action::Reopen) {
            return self.inspect_reopen();
        }
        if self.prepare_refusal() == Some(PrepareRefusal::Blocked) {
            return Err(refuse(RefusalCode::SessionBlocked, SESSION_BLOCKED));
        }
        if !matches!(action, Action::ClearSelection) {
            self.verify_catalog()?;
        }
        // One rule for the desktop and the sandbox: a change is prepared only
        // while the active view lies in the catalog's edit area. Undo and Redo
        // only reverse published steps.
        if !self.catalog.editable()
            && !matches!(
                action,
                Action::Select { .. }
                    | Action::ClearSelection
                    | Action::Undo
                    | Action::Redo
                    | Action::Reopen
            )
        {
            return Err(refuse(RefusalCode::ScopeOutsideView, VIEW_ONLY));
        }
        match action {
            Action::ClearSelection => {
                self.selection = None;
                Ok(())
            }
            Action::Select { generation, key } => {
                self.verify_revision(self.history.document().revision())?;
                if generation != self.generation || !self.valid_key(&key) {
                    return Err(refuse(
                        RefusalCode::SelectionStale,
                        "stale frame or unknown semantic selection",
                    ));
                }
                self.selection = Some(key);
                Ok(())
            }
            Action::Move {
                uid,
                x,
                y,
                expected,
            } => {
                let world = self.history.document().world();
                let code = if self.catalog.can_move(world, &uid) {
                    // Granted: only the destination can be outside the view.
                    (!self.in_bounds(x, y)).then_some(RefusalCode::ScopeOutsideView)
                } else {
                    Some(self.object_grant_refusal(&uid, |_| true))
                };
                if let Some(code) = code {
                    return Err(refuse(code, "movement capability or bounds refused"));
                }
                let object = world
                    .object(&uid)
                    .ok_or_else(|| refuse(RefusalCode::TargetUnknown, "unknown UID"))?;
                let location = world
                    .object_location(&uid)
                    .ok_or_else(|| refuse(RefusalCode::TargetUnknown, "unknown UID location"))?;
                // The catalog refuses carried `movable_uids` when it loads
                // and revalidates before every dispatch, so a carried object
                // cannot reach this check today; it stays coded like every
                // other carried target.
                let code = match crate::grants::move_scope(&self.catalog, location) {
                    crate::grants::MoveScope::InView => None,
                    crate::grants::MoveScope::OtherPlaneOrLayer => {
                        Some(RefusalCode::ScopeOutsideView)
                    }
                    crate::grants::MoveScope::Carried => Some(RefusalCode::TargetUnsupported),
                };
                if let Some(code) = code {
                    return Err(refuse(
                        code,
                        "only placed objects in the active spatial layer can move",
                    ));
                }
                if location.chunk.1 == x.div_euclid(32) && location.chunk.2 == y.div_euclid(32) {
                    let chunk = world
                        .planes()
                        .get(&location.plane)
                        .and_then(|plane| plane.chunks.get(&location.chunk))
                        .ok_or_else(|| {
                            refuse(
                                RefusalCode::SourceInvalid,
                                "missing authoritative object chunk",
                            )
                        })?;
                    let old_at = object.at.ok_or_else(|| {
                        refuse(
                            RefusalCode::TargetUnsupported,
                            "placed object has no coordinates",
                        )
                    })?;
                    let at = [
                        u16::try_from(x.rem_euclid(32))
                            .map_err(|_| refuse(RefusalCode::Internal, "local x overflow"))?,
                        u16::try_from(y.rem_euclid(32))
                            .map_err(|_| refuse(RefusalCode::Internal, "local y overflow"))?,
                    ];
                    let index = location.path[0];
                    // World 0.2 forbids object-relative set of `at`. A document
                    // pointer plus UID/prototype/old-value tests provides the
                    // supported order-preserving transaction for this chunk.
                    let mut operations = vec![
                        json!({"op":"test","object":{"uid":uid},"pointer":["proto"],"value":object.proto}),
                        json!({"op":"test","path":chunk.path,"pointer":["objects",index,"uid"],"value":uid}),
                        json!({"op":"test","path":chunk.path,"pointer":["objects",index,"at"],"value":old_at}),
                    ];
                    // Replace only changed scalar leaves, preserving array
                    // comments, whitespace and the untouched axis's spelling.
                    // A no-op remains tests only, with no recovery record.
                    for axis in 0..2 {
                        if old_at[axis] != at[axis] {
                            operations.push(json!({"op":"set","path":chunk.path,"pointer":["objects",index,"at",axis],"expect":old_at[axis],"value":at[axis]}));
                        }
                    }
                    self.verify_revision(expected)?;
                    let guards = self.coordinate_guards(&uid, old_at, at)?;
                    self.prepare_guarded_operations(expected, &operations, Some(&guards))
                } else {
                    // Crossing chunks uses the released relocation operation;
                    // exporters may refuse order changes they cannot represent.
                    self.prepare(expected, &json!({"op":"object.move","uid":uid,"expect":{"proto":object.proto},"to":{"at":[x,y]}}))
                }
            }
            Action::SetField {
                uid,
                field,
                value,
                expected,
            } => {
                bounded_value(&value)?;
                let world = self.history.document().world();
                if !self.catalog.can_edit_field(world, &uid, &field) {
                    return Err(refuse(
                        self.object_grant_refusal(&uid, |grant| grant.fields.contains(&field)),
                        "field capability or value budget refused",
                    ));
                }
                if world.profile().object_fields.field(&field).is_none() {
                    return Err(refuse(
                        RefusalCode::TargetUnknown,
                        "field absent from authoritative schema",
                    ));
                }
                let object = world
                    .object(&uid)
                    .ok_or_else(|| refuse(RefusalCode::TargetUnknown, "unknown UID"))?;
                if object.fields.is_empty() {
                    self.verify_revision(expected)?;
                    if self.inspect_object_source(&uid, |_, object| {
                        Ok(object.get("fields").is_none())
                    })? {
                        // Create only a proven-absent parent. Never replace an
                        // existing empty container, which can contain comments.
                        return self.prepare_operations(expected, &[
                            json!({"op":"test","object":{"uid":uid},"pointer":["fields"],"absent":true}),
                            json!({"op":"set","object":{"uid":uid},"pointer":["fields"],"value":{(field):value}}),
                        ]);
                    }
                }
                let mut op = json!({"op":"set","object":{"uid":uid},"pointer":["fields",field],"value":value});
                if !object.fields.iter().any(|(name, _)| name == &field) {
                    return self.prepare(expected, &op);
                }
                // Expect the stored value as the source spells it: the
                // model's value cannot say whether `2` was written `2`,
                // `2.0` or `2e0`, and World compares the spelling.
                op["expect"] = Value::Null;
                self.verify_revision(expected)?;
                let spelling = SourceSpellings {
                    operations: 1,
                    guards: vec![(0, "expect", self.field_spelling(&uid, &field)?)],
                };
                self.prepare_guarded_operations(expected, &[op], Some(&spelling))
            }
            Action::Paint {
                plane,
                layer,
                grid,
                x,
                y,
                proto,
                expected,
            } => {
                let cells =
                    self.terrain_cells(&plane, layer, &grid, &[[x, y]], proto.as_deref(), false)?;
                self.prepare(expected,&json!({"op":"terrain.set","plane":plane,"layer":layer,"grid":grid,"cells":cells}))
            }
            Action::PaintStroke {
                plane,
                layer,
                grid,
                cells,
                proto,
                by_terrain,
                expected,
            } => {
                let cells = cell_operations(
                    self.stroke_plan(&plane, layer, &grid, &cells, proto.as_deref(), by_terrain)?,
                    proto.as_deref(),
                );
                // One gesture is one operation, so notes, recovery, undo and
                // redo each treat the whole stroke as a single World change.
                self.prepare(expected,&json!({"op":"terrain.set","plane":plane,"layer":layer,"grid":grid,"cells":cells}))
            }
            Action::FillTerrain {
                plane,
                layer,
                grid,
                x,
                y,
                proto,
                contiguous,
                by_terrain,
                expected,
            } => {
                let cells = cell_operations(
                    self.fill_plan(
                        &plane,
                        layer,
                        &grid,
                        [x, y],
                        proto.as_deref(),
                        contiguous,
                        by_terrain,
                    )?,
                    proto.as_deref(),
                );
                // The same single operation as a brush stroke: replay of a
                // recorded fill on the same World gives the same bytes.
                self.prepare(expected,&json!({"op":"terrain.set","plane":plane,"layer":layer,"grid":grid,"cells":cells}))
            }
            Action::ScatterTerrain {
                plane,
                layer,
                grid,
                cells,
                palette,
                seed,
                expected,
            } => {
                let cells: Vec<Value> = self
                    .scatter_plan(&plane, layer, &grid, &cells, &palette, seed)?
                    .into_iter()
                    .map(|(at, before, value)| json!({"at":at,"value":value,"expect":before}))
                    .collect();
                // One gesture, one operation, as for a brush stroke.
                self.prepare(expected,&json!({"op":"terrain.set","plane":plane,"layer":layer,"grid":grid,"cells":cells}))
            }
            Action::AdjustHeights {
                plane,
                layer,
                cells,
                amount,
                walkable,
                expected,
            } => {
                let cells: Vec<Value> = crate::sculpt::plan(
                    self.history.document().world(),
                    &self.catalog,
                    &plane,
                    layer,
                    &cells,
                    amount,
                    walkable,
                )?
                .into_iter()
                .map(|(at, before, after)| json!({"at":at,"value":after,"expect":before}))
                .collect();
                // One gesture, one operation, on the chunks' height grids.
                self.prepare(
                    expected,
                    &json!({"op":"terrain.set","plane":plane,"layer":layer,"grid":"height","cells":cells}),
                )
            }
            Action::FlattenHeights {
                plane,
                layer,
                cells,
                target,
                walkable,
                expected,
            } => {
                let cells: Vec<Value> = crate::sculpt::flatten_plan(
                    self.history.document().world(),
                    &self.catalog,
                    &plane,
                    layer,
                    &cells,
                    target,
                    walkable,
                )?
                .into_iter()
                .map(|(at, before, after)| json!({"at":at,"value":after,"expect":before}))
                .collect();
                self.prepare(
                    expected,
                    &json!({"op":"terrain.set","plane":plane,"layer":layer,"grid":"height","cells":cells}),
                )
            }
            Action::SmoothHeights {
                plane,
                layer,
                cells,
                kernel,
                walkable,
                expected,
            } => {
                let cells: Vec<Value> = crate::sculpt::smooth_plan(
                    self.history.document().world(),
                    &self.catalog,
                    &plane,
                    layer,
                    &cells,
                    kernel,
                    walkable,
                )?
                .0
                .into_iter()
                .map(|(at, before, after)| json!({"at":at,"value":after,"expect":before}))
                .collect();
                self.prepare(
                    expected,
                    &json!({"op":"terrain.set","plane":plane,"layer":layer,"grid":"height","cells":cells}),
                )
            }
            Action::RampHeights {
                plane,
                layer,
                from,
                to,
                radius,
                from_height,
                to_height,
                check_walkable,
                expected,
            } => {
                let ramp = crate::ramp::Ramp {
                    from,
                    to,
                    radius,
                    from_height,
                    to_height,
                };
                let cells: Vec<Value> = crate::ramp::plan(
                    self.history.document().world(),
                    &self.catalog,
                    &plane,
                    layer,
                    &ramp,
                    check_walkable,
                )?
                .into_iter()
                .map(|(at, before, after)| json!({"at":at,"value":after,"expect":before}))
                .collect();
                // One ramp, one operation, as for a stroke.
                self.prepare(
                    expected,
                    &json!({"op":"terrain.set","plane":plane,"layer":layer,"grid":"height","cells":cells}),
                )
            }
            Action::CliffHeights {
                plane,
                layer,
                from,
                to,
                radius,
                drop,
                top,
                bottom,
                expected,
            } => {
                let cliff = crate::cliff::Cliff {
                    from,
                    to,
                    radius,
                    drop,
                    top,
                    bottom,
                };
                let cells: Vec<Value> = crate::cliff::plan(
                    self.history.document().world(),
                    &self.catalog,
                    &plane,
                    layer,
                    &cliff,
                )?
                .into_iter()
                .map(|(at, before, after)| json!({"at":at,"value":after,"expect":before}))
                .collect();
                // One cliff, one operation, as for a ramp.
                self.prepare(
                    expected,
                    &json!({"op":"terrain.set","plane":plane,"layer":layer,"grid":"height","cells":cells}),
                )
            }
            Action::DrawRoad {
                plane,
                layer,
                points,
                heights,
                style,
                radius,
                seed,
                check_walkable,
                by_terrain,
                expected,
            } => {
                let road = crate::draw_road::StyledRoad {
                    points,
                    heights,
                    style,
                    radius,
                    seed,
                    check_walkable,
                    by_terrain,
                };
                self.draw_road(&plane, layer, &road, expected)
            }
            Action::PaintZones {
                plane,
                layer,
                cells,
                zone,
                expected,
            } => {
                let cells: Vec<Value> = self
                    .zone_plan(&plane, layer, &cells, zone.as_deref())?
                    .into_iter()
                    .map(|(at, before)| json!({"at":at,"value":zone,"expect":before}))
                    .collect();
                // The pick grid is a ground layer; the edited grid is `zone`.
                self.prepare(
                    expected,
                    &json!({"op":"terrain.set","plane":plane,"layer":layer,"grid":"zone","cells":cells}),
                )
            }
            Action::Remove { uid, expected } => {
                let world = self.history.document().world();
                let object = world
                    .object(&uid)
                    .ok_or_else(|| refuse(RefusalCode::TargetUnknown, "unknown UID"))?;
                if !self.catalog.editing().objects.contains_key(&object.proto) {
                    return Err(refuse(
                        RefusalCode::GrantMissing,
                        "deletion capability refused: the catalog does not grant this object's prototype",
                    ));
                }
                // The same active-view scope as every per-prototype grant.
                if !self.catalog.can_delete(world, &uid) {
                    return Err(refuse(
                        self.object_grant_refusal(&uid, |_| true),
                        "only placed objects in the active view can be deleted",
                    ));
                }
                // Addressed by uid and guarded by prototype, like the
                // cross-chunk move: the inverse reinserts the exact bytes.
                self.prepare(
                    expected,
                    &json!({"op":"object.remove","uid":uid,"expect":{"proto":object.proto}}),
                )
            }
            Action::RemoveObjects {
                plane,
                layer,
                cells,
                protos,
                skip_layers,
                expected,
            } => {
                let found = crate::remove_objects::plan(
                    self.history.document().world(),
                    &self.catalog,
                    &plane,
                    layer,
                    &cells,
                    (protos.as_deref(), skip_layers.as_deref()),
                )?;
                let operations: Vec<Value> = found
                    .removals
                    .iter()
                    .map(|removal| crate::remove_objects::operation(&plane, layer, removal))
                    .collect();
                // One transaction: one undo step, and World's exact inverse
                // reinserts every object, inventory included, byte for byte.
                self.prepare_operations(expected, &operations)
            }
            Action::Place {
                plane,
                layer,
                x,
                y,
                proto,
                facing,
                look,
                expected,
            } => {
                let kind = (proto.as_str(), facing.as_deref(), look.as_ref());
                self.place(&plane, layer, [x, y], kind, expected)
            }
            Action::PlaceObjects {
                plane,
                layer,
                x,
                y,
                objects,
                expected,
            } => self.place_objects(&plane, layer, [x, y], &objects, expected),
            Action::ScatterObjects {
                plane,
                layer,
                cells,
                scatter,
                seed,
                expected,
            } => self.scatter_objects(&plane, layer, &cells, &scatter, seed, expected),
            action @ (Action::RenameZone { .. }
            | Action::SetZoneParent { .. }
            | Action::CreateZone { .. }
            | Action::DeleteZone { .. }) => self.manage_zones(&action),
            action @ (Action::CreateAnchor { .. }
            | Action::MoveAnchor { .. }
            | Action::DeleteAnchor { .. }) => self.edit_anchors(&action),
            Action::SetPortal {
                uid,
                target,
                expected,
            } => self.edit_portal(&uid, target.as_ref(), expected),
            Action::Reorder { uid, to, expected } => self.reorder(&uid, to, expected),
            Action::SetSubLayer {
                uid,
                sub_layer,
                expected,
            } => self.set_sub_layer(&uid, sub_layer, expected),
            Action::SetLook {
                uid,
                look,
                expected,
            } => self.set_look(&uid, look.as_ref(), expected),
            Action::Undo | Action::Redo => {
                self.verify_revision(self.history.document().revision())?;
                let result = if matches!(action, Action::Undo) {
                    self.history.prepare_undo()
                } else {
                    self.history.prepare_redo()
                };
                result.map_err(|e| SessionError::history(&e))?;
                self.invalidate_frame()
            }
            Action::Reopen => unreachable!(),
        }
    }
    /// A styled road: its plan ([`crate::draw_road::plan`]). Without wall
    /// pieces to place or re-orient, the ground and heights alone, as
    /// before walls. Otherwise the revision, one new uid per placed piece
    /// (each unused in the World and among the road's own), drawn in the
    /// pieces' order, as for a stamp, and the re-orienting `set`s. One
    /// transaction: the ground, then the heights, then one
    /// `object.insert` per piece, then the `set`s of the re-oriented
    /// pieces, so undo and redo treat the whole road as one step.
    fn draw_road(
        &mut self,
        plane: &str,
        layer: i32,
        road: &crate::draw_road::StyledRoad,
        expected: [u8; 32],
    ) -> Result<(), SessionError> {
        let world = self.history.document().world();
        let plan = crate::draw_road::plan(world, &self.catalog, plane, layer, road)?;
        let operations = crate::draw_road::operations(plane, layer, &plan);
        if plan.walls.pieces.is_empty() && plan.walls.reoriented.is_empty() {
            let notes = crate::walls::notes(&plan.walls);
            self.prepare_operations(expected, &operations)?;
            self.road_notes = notes;
            return Ok(());
        }
        self.verify_revision(expected)?;
        let mut uids: Vec<String> = Vec::with_capacity(plan.walls.pieces.len());
        // A refusal past here (the uid source, World) has drawn uids, as
        // for a stamp.
        for _ in &plan.walls.pieces {
            let taken = |uid: &str| {
                world.object_location(uid).is_some() || uids.iter().any(|drawn| drawn == uid)
            };
            let drawn = crate::uid::unused_uid(self.uids.as_mut(), taken).map_err(|error| {
                SessionError::new(RefusalCode::UidUnavailable, error.to_string())
            })?;
            uids.push(drawn);
        }
        let mut written: Vec<String> = operations.iter().map(Value::to_string).collect();
        for (piece, uid) in plan.walls.pieces.iter().zip(&uids) {
            // The style resolved, so every piece is granted.
            let grant = self
                .catalog
                .editing()
                .objects
                .get(piece.proto)
                .ok_or_else(|| {
                    refuse(
                        RefusalCode::GrantMissing,
                        "road wall refused: the catalog does not grant a piece's prototype",
                    )
                })?;
            written.push(insert_operation(
                plane,
                layer,
                piece.at,
                piece.proto,
                grant,
                uid,
            ));
        }
        // The existing pieces at or beside the ends, re-oriented in place
        // (owner, 2026-12-06): a `set` of the prototype, and of the render
        // layer when the new piece's grant names another, addressed by
        // tile and index (no insert lands on their tiles, a skipped end tile
        // included), so the object
        // keeps its uid, fields, inventory and place in its stack.
        for piece in &plan.walls.reoriented {
            let grant = self
                .catalog
                .editing()
                .objects
                .get(piece.to)
                .ok_or_else(|| {
                    refuse(
                        RefusalCode::GrantMissing,
                        "road wall refused: the catalog does not grant a piece's prototype",
                    )
                })?;
            let object =
                json!({"plane": plane, "layer": layer, "at": piece.at, "index": piece.index});
            written.push(
                json!({"op": "set", "object": object, "pointer": ["proto"],
                    "value": piece.to, "expect": piece.from})
                .to_string(),
            );
            if piece.layer.as_deref() != Some(grant.layer.as_str()) {
                let mut set = json!({"op": "set", "object": object, "pointer": ["layer"],
                    "value": grant.layer});
                if let Some(layer) = &piece.layer {
                    set["expect"] = json!(layer);
                }
                written.push(set.to_string());
            }
        }
        let notes = crate::walls::notes(&plan.walls);
        let encode = |text: &str| Value::String(text.into()).to_string();
        let text = format!(
            "{{\"format\":\"tilewright.transaction/1\",\"title\":\"Editor semantic action\",\"actor\":{},\"operations\":[{}]}}",
            encode(self.actor.as_str()),
            written.join(",")
        );
        // History seals the complete consulted file base and enforces full
        // World revision; World validates each new piece, defaults included.
        self.history
            .prepare(expected, "editor:action", &text)
            .map_err(|e| SessionError::history(&e))?;
        self.placing_objects = uids;
        self.road_notes = notes;
        self.invalidate_frame()
    }
    /// One `object.insert` of a granted prototype on a tile of the active
    /// view, appended on top of the tile's stack, with a new unused uid,
    /// the grant's render layer and its defaults, and the facing and look
    /// when given.
    fn place(
        &mut self,
        plane: &str,
        layer: i32,
        [x, y]: [i64; 2],
        (proto, facing, look): (&str, Option<&str>, Option<&VariantChoice>),
        expected: [u8; 32],
    ) -> Result<(), SessionError> {
        let grant = self.catalog.editing().objects.get(proto).ok_or_else(|| {
            refuse(
                RefusalCode::GrantMissing,
                "placement capability refused: the catalog does not grant this prototype",
            )
        })?;
        let facing = match facing {
            None => None,
            Some(value) => {
                let member = self
                    .catalog
                    .facing(proto)
                    .filter(|member| member.offers(value))
                    .ok_or_else(|| {
                        refuse(
                            RefusalCode::InputInvalid,
                            "placement refused: the prototype's catalog facing does not offer this value",
                        )
                    })?;
                Some((member.field.clone(), value.to_owned()))
            }
        };
        if let Some(look) = look {
            look::offered(self.history.document().world(), proto, look)?;
        }
        if !self.catalog.tile_in_active_view(plane, layer, x, y) {
            return Err(refuse(
                RefusalCode::ScopeOutsideView,
                "objects can only be placed on tiles of the active view",
            ));
        }
        self.verify_revision(expected)?;
        let world = self.history.document().world();
        let uid = crate::uid::unused_uid(self.uids.as_mut(), |uid| {
            world.object_location(uid).is_some()
        })
        .map_err(|error| SessionError::new(RefusalCode::UidUnavailable, error.to_string()))?;
        let operation = insert_operation_with(
            plane,
            layer,
            [x, y],
            proto,
            grant,
            &uid,
            facing
                .as_ref()
                .map(|(field, value)| (field.as_str(), value.as_str())),
            look,
        );
        self.prepare_inserts(expected, &[operation])?;
        self.placing = Some(uid);
        self.invalidate_frame()
    }
    /// A stamp: one `object.insert` per member, in member order, each
    /// exactly what [`Session::place`] writes for one object on the
    /// member's tile, in one transaction. Every refusal comes before
    /// anything is prepared: the members (count and offsets), then every
    /// member's grant and look, then every member's tile, then the revision,
    /// then the uids (each unused in the World and among the stamp's own).
    fn place_objects(
        &mut self,
        plane: &str,
        layer: i32,
        anchor: [i64; 2],
        objects: &[crate::stamp::StampObject],
        expected: [u8; 32],
    ) -> Result<(), SessionError> {
        crate::stamp::check_objects(objects)?;
        let mut grants = Vec::with_capacity(objects.len());
        for (index, object) in objects.iter().enumerate() {
            let grant = self
                .catalog
                .editing()
                .objects
                .get(&object.proto)
                .ok_or_else(|| {
                    SessionError::new(
                        RefusalCode::GrantMissing,
                        format!(
                            "placement capability refused: the catalog does not grant the prototype of stamp object {}",
                            index + 1
                        ),
                    )
                })?;
            if let Some(look) = &object.look {
                look::offered(self.history.document().world(), &object.proto, look).map_err(
                    |error| {
                        SessionError::new(
                            error.code(),
                            format!("stamp object {}: {}", index + 1, error.message()),
                        )
                    },
                )?;
            }
            grants.push(grant);
        }
        let mut tiles = Vec::with_capacity(objects.len());
        for (index, object) in objects.iter().enumerate() {
            let tile = crate::stamp::member_tile(anchor, object.offset)
                .filter(|[x, y]| self.catalog.tile_in_active_view(plane, layer, *x, *y))
                .ok_or_else(|| {
                    SessionError::new(
                        RefusalCode::ScopeOutsideView,
                        format!(
                            "objects can only be placed on tiles of the active view: stamp object {} is outside it",
                            index + 1
                        ),
                    )
                })?;
            tiles.push(tile);
        }
        self.verify_revision(expected)?;
        let uids = new_uids(
            self.uids.as_mut(),
            self.history.document().world(),
            objects.len(),
        )?;
        let operations: Vec<String> = objects
            .iter()
            .zip(&grants)
            .zip(tiles.iter().zip(&uids))
            .map(|((object, grant), (tile, uid))| {
                insert_operation_with(
                    plane,
                    layer,
                    *tile,
                    &object.proto,
                    grant,
                    uid,
                    None,
                    object.look.as_ref(),
                )
            })
            .collect();
        self.prepare_inserts(expected, &operations)?;
        self.placing_objects = uids;
        self.invalidate_frame()
    }
    /// An object scatter: one `object.insert` per object of its plan, in one
    /// transaction. Every refusal comes before anything is prepared: the
    /// plan's, then the revision, then the uids.
    fn scatter_objects(
        &mut self,
        plane: &str,
        layer: i32,
        cells: &[[i64; 2]],
        scatter: &ObjectScatter,
        seed: u32,
        expected: [u8; 32],
    ) -> Result<(), SessionError> {
        let plan = crate::scatter_objects::plan(
            self.history.document().world(),
            &self.catalog,
            plane,
            layer,
            cells,
            scatter,
            seed,
        )?;
        self.verify_revision(expected)?;
        let uids = new_uids(
            self.uids.as_mut(),
            self.history.document().world(),
            plan.objects.len(),
        )?;
        let mut operations = Vec::with_capacity(uids.len());
        for (object, uid) in plan.objects.iter().zip(&uids) {
            let entry = &scatter.entries[object.entry];
            // The plan checked every entry's grant.
            let grant = self
                .catalog
                .editing()
                .objects
                .get(&entry.proto)
                .ok_or_else(|| {
                    refuse(
                        RefusalCode::GrantMissing,
                        "object scatter refused: the catalog does not grant an entry's prototype",
                    )
                })?;
            operations.push(insert_operation_with(
                plane,
                layer,
                object.at,
                &entry.proto,
                grant,
                uid,
                None,
                entry.look.as_ref(),
            ));
        }
        self.prepare_inserts(expected, &operations)?;
        self.placing_objects = uids;
        self.invalidate_frame()
    }
    /// Prepare the transaction of `operations`, each an `object.insert`
    /// already written as text by [`insert_operation`].
    fn prepare_inserts(
        &mut self,
        expected: [u8; 32],
        operations: &[String],
    ) -> Result<(), SessionError> {
        let encode = |text: &str| Value::String(text.into()).to_string();
        let text = format!(
            "{{\"format\":\"tilewright.transaction/1\",\"title\":\"Editor semantic action\",\"actor\":{},\"operations\":[{}]}}",
            encode(self.actor.as_str()),
            operations.join(",")
        );
        // History seals the complete consulted file base and enforces full
        // World revision; World validates each new object, defaults included.
        self.history
            .prepare(expected, "editor:action", &text)
            .map_err(|error| {
                SessionError::new(
                    RefusalCode::of_history(&error),
                    format!("placement refused: {error}"),
                )
            })?;
        Ok(())
    }
    /// Publish the prepared change after retaining its inverse.
    fn publish(&mut self, recovery: &mut impl RecoveryStore) -> Result<(), SessionError> {
        // The catalog and source are checked again here, so one changed
        // since preparation (or by the check) refuses before retention.
        self.verify_catalog()?;
        self.verify_revision(self.history.document().revision())?;
        let changed = self
            .history
            .pending()
            .is_some_and(|pending| pending.changed().next().is_some());
        self.status.applied = None;
        self.status.durable = None;
        self.status.cleaned = None;
        self.status.phase = SessionPhase::Retaining;
        // Existing History calls retain immediately before publish. The wrapper
        // advances the session phase only when retention has succeeded.
        let mut retaining = Retaining {
            store: recovery,
            phase: &mut self.status.phase,
        };
        let result = self
            .history
            .commit(&mut retaining, &tilewright_edit::PublishOptions::default());
        match result {
            Ok(published) => {
                self.status.phase = SessionPhase::Ready;
                self.status.applied = Some(changed);
                self.status.durable = Some(published.durable);
                self.status.cleaned = Some(true);
                self.status.message =
                    "Published World workspace and reloaded verified result".into();
                // A published placement selects the new object by its uid,
                // the same semantic key a click on it would give.
                if let Some(uid) = self.placing.take() {
                    self.selection = Some(SelectionKey::Object { uid });
                }
                self.revalidate_selection();
                self.invalidate_frame()
            }
            Err(error) => {
                self.status.message = error.to_string();
                match &error {
                    tilewright_editor_commands::Error::Publish(e) => {
                        self.status.applied = Some(e.applied);
                        self.status.durable = Some(e.durable);
                        self.status.cleaned = Some(e.cleaned);
                    }
                    tilewright_editor_commands::Error::PublishedStateChanged {
                        published, ..
                    } => {
                        self.status.applied = Some(true);
                        self.status.durable = Some(published.durable);
                        self.status.cleaned = Some(true);
                    }
                    _ => {}
                }
                self.status.phase = if self.history.needs_reload() {
                    SessionPhase::Blocked
                } else {
                    SessionPhase::Ready
                };
                Err(SessionError::history(&error))
            }
        }
    }
    fn inspect_reopen(&mut self) -> Result<(), SessionError> {
        let reopened = match self.history.document().current_revision() {
            Ok(revision) => revision,
            Err(error) => {
                self.status.phase = SessionPhase::Blocked;
                return Err(SessionError::new(
                    RefusalCode::SourceInvalid,
                    format!(
                        "reopen inspection failed: {error}; preserve recovery and inspect source"
                    ),
                ));
            }
        };
        if let Err(error) = self.verify_catalog() {
            self.status.phase = SessionPhase::Blocked;
            return Err(error);
        }
        self.invalidate_frame()?;
        if self.history.needs_reload() || reopened != self.history.document().revision() {
            self.status.phase = SessionPhase::Blocked;
            self.status.message="Reopen inspection complete; source differs or publication uncertain. Preserve recovery; open a fresh explicitly inspected session".into();
            return Err(refuse(RefusalCode::ReopenBlocked, &self.status.message));
        }
        self.selection = None;
        self.status.message = "Reopen verified committed source revision".into();
        Ok(())
    }
}
/// Whether `action` is an edit: one that prepares a new World change, as
/// opposed to selection, history and reopen actions.
fn is_edit(action: &Action) -> bool {
    match action {
        Action::Move { .. }
        | Action::SetField { .. }
        | Action::Paint { .. }
        | Action::PaintStroke { .. }
        | Action::FillTerrain { .. }
        | Action::ScatterTerrain { .. }
        | Action::AdjustHeights { .. }
        | Action::FlattenHeights { .. }
        | Action::SmoothHeights { .. }
        | Action::RampHeights { .. }
        | Action::CliffHeights { .. }
        | Action::DrawRoad { .. }
        | Action::PaintZones { .. }
        | Action::Remove { .. }
        | Action::RemoveObjects { .. }
        | Action::Place { .. }
        | Action::PlaceObjects { .. }
        | Action::ScatterObjects { .. }
        | Action::RenameZone { .. }
        | Action::SetZoneParent { .. }
        | Action::CreateZone { .. }
        | Action::DeleteZone { .. }
        | Action::CreateAnchor { .. }
        | Action::MoveAnchor { .. }
        | Action::DeleteAnchor { .. }
        | Action::SetPortal { .. }
        | Action::Reorder { .. }
        | Action::SetSubLayer { .. }
        | Action::SetLook { .. } => true,
        Action::Select { .. }
        | Action::ClearSelection
        | Action::Undo
        | Action::Redo
        | Action::Reopen => false,
    }
}

/// `count` new uids, each unused in `world` and among themselves.
fn new_uids(
    source: &mut dyn UidSource,
    world: &World,
    count: usize,
) -> Result<Vec<String>, SessionError> {
    let mut uids: Vec<String> = Vec::with_capacity(count);
    for _ in 0..count {
        let taken = |uid: &str| {
            world.object_location(uid).is_some() || uids.iter().any(|drawn| drawn == uid)
        };
        let drawn = crate::uid::unused_uid(source, taken)
            .map_err(|error| SessionError::new(RefusalCode::UidUnavailable, error.to_string()))?;
        uids.push(drawn);
    }
    Ok(uids)
}

/// One `object.insert` of `proto` on plane tile `at`, on top of the tile's
/// stack, as text. Written as text so the placed object keeps this member
/// order in source: uid, prototype, render layer, then the defaults in
/// catalog order. Every value is JSON-encoded; defaults are canonical JSON.
fn insert_operation(
    plane: &str,
    layer: i32,
    at: [i64; 2],
    proto: &str,
    grant: &tilewright_editor_preview::ObjectGrant,
    uid: &str,
) -> String {
    insert_operation_with(plane, layer, at, proto, grant, uid, None, None)
}
/// [`insert_operation`] with `facing`, `(field, value)`: the field is
/// written with the value, where the grant's defaults give it or else
/// after them (ADR 0022); and with `look`, as the member `mix` or `variant`
/// after the prototype (ADR 0025).
#[allow(clippy::too_many_arguments)]
fn insert_operation_with(
    plane: &str,
    layer: i32,
    [x, y]: [i64; 2],
    proto: &str,
    grant: &tilewright_editor_preview::ObjectGrant,
    uid: &str,
    facing: Option<(&str, &str)>,
    look: Option<&VariantChoice>,
) -> String {
    let encode = |text: &str| Value::String(text.into()).to_string();
    let mut object = format!("{{\"uid\":{},\"proto\":{}", encode(uid), encode(proto));
    if let Some(look) = look {
        let (member, id) = look::member(look);
        let _ = write!(object, ",\"{member}\":{}", encode(id));
    }
    let _ = write!(object, ",\"layer\":{}", encode(&grant.layer));
    let mut fields: Vec<(&str, String)> = grant
        .defaults
        .iter()
        .map(|(name, value)| (name.as_str(), value.clone()))
        .collect();
    if let Some((field, value)) = facing {
        match fields.iter_mut().find(|(name, _)| *name == field) {
            Some(entry) => entry.1 = encode(value),
            None => fields.push((field, encode(value))),
        }
    }
    if !fields.is_empty() {
        object.push_str(",\"fields\":{");
        for (index, (name, value)) in fields.iter().enumerate() {
            if index > 0 {
                object.push(',');
            }
            object.push_str(&encode(name));
            object.push(':');
            object.push_str(value);
        }
        object.push('}');
    }
    object.push('}');
    format!(
        "{{\"op\":\"object.insert\",\"plane\":{},\"layer\":{layer},\"at\":[{x},{y}],\"object\":{object}}}",
        encode(plane)
    )
}

/// A stroke's cells: at least one, at most the stroke cap, distinct and in
/// order.
pub(crate) fn stroke_cells(cells: &[[i64; 2]]) -> Result<(), SessionError> {
    if cells.is_empty() || cells.len() > crate::brush::MAXIMUM_STROKE_CELLS {
        return Err(refuse(
            RefusalCode::InputBudget,
            "brush stroke cell count refused",
        ));
    }
    if !cells.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(refuse(
            RefusalCode::InputInvalid,
            "brush stroke cells must be distinct and ordered",
        ));
    }
    Ok(())
}

/// `terrain.set` cell entries setting `proto` (`null` for an erase), each
/// expecting its value.
fn cell_operations(changes: Vec<TerrainChange<'_>>, proto: Option<&str>) -> Vec<Value> {
    changes
        .into_iter()
        .map(|(at, before)| json!({"at":at,"value":proto,"expect":before}))
        .collect()
}

struct Retaining<'a, R> {
    store: &'a mut R,
    phase: &'a mut SessionPhase,
}
impl<R: RecoveryStore> RecoveryStore for Retaining<'_, R> {
    fn retain(&mut self, inverse: &str) -> Result<(), String> {
        self.store.retain(inverse)?;
        *self.phase = SessionPhase::Publishing;
        Ok(())
    }
}

/// Bound arbitrary action values before serde allocates their escaped encoding.
fn bounded_value(value: &Value) -> Result<(), SessionError> {
    let mut pending = vec![(value, 0usize)];
    let mut bytes = 0usize;
    let mut count = 0usize;
    while let Some((value, depth)) = pending.pop() {
        count += 1;
        if depth > 8 || count > 4096 {
            return Err(refuse(
                RefusalCode::InputBudget,
                "field value nesting or entry budget exceeded",
            ));
        }
        let size = match value {
            Value::String(text) => text.len().checked_mul(6).and_then(|v| v.checked_add(3)),
            Value::Array(values) => {
                if values.len() > 4096usize.saturating_sub(count + pending.len()) {
                    return Err(refuse(
                        RefusalCode::InputBudget,
                        "field value entry budget exceeded",
                    ));
                }
                pending.extend(values.iter().map(|v| (v, depth + 1)));
                Some(values.len() + 2)
            }
            Value::Object(values) => {
                if values.len() > 4096usize.saturating_sub(count + pending.len()) {
                    return Err(refuse(
                        RefusalCode::InputBudget,
                        "field value entry budget exceeded",
                    ));
                }
                let mut keys = Some(2usize);
                for (key, value) in values {
                    keys = keys.and_then(|n| {
                        key.len()
                            .checked_mul(6)
                            .and_then(|k| n.checked_add(k))
                            .and_then(|n| n.checked_add(4))
                    });
                    pending.push((value, depth + 1));
                }
                keys
            }
            _ => Some(32),
        };
        bytes = size
            .and_then(|size| bytes.checked_add(size))
            .filter(|size| *size <= 65536)
            .ok_or_else(|| {
                refuse(
                    RefusalCode::InputBudget,
                    "field value encoded byte budget exceeded",
                )
            })?;
    }
    Ok(())
}
