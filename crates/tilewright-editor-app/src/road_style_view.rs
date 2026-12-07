// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Terrain mode's road styles (docs/OFFLINE-PROTOTYPE.md#road-styles):
//! with the Road rule, the sidebar lists the catalog's
//! `editing.road_styles`, and with one chosen the road's clicked points
//! become one `draw_road` change instead of a paint or scatter
//! ([`tilewright_editor_ui::tools::ToolState::styled_road`],
//! `decisions/0019-draw-road.md`). Its heights are sampled from the
//! committed World as each point is clicked. While it is drawn the ground
//! cells finishing it would paint are marked in the brush preview's white
//! and the heights it would change with Sculpt mode's magenta marks, and
//! the status line counts both and names the style, all from the engine's
//! own plan ([`tilewright_editor_ui::Session::draw_road_changes`]), the
//! code the dispatch runs, so the preview and Enter never disagree.
//! Nothing here writes.
use super::{Application, Result, UiRows, cell_shape};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use tilewright_editor_document::terminal_field;
use tilewright_editor_preview::{RoadHeights, RoadStyle, SelectionKey};
use tilewright_editor_ui::draw_road::StyledRoad;
use tilewright_editor_ui::tools::ROAD_NEEDS_TWO;

/// The Keep walkable row while a road style without heights is chosen:
/// there is no slope to check, and the toggle stays as it is.
pub(super) const WALKABLE_NOT_FOR_STYLE_ROW: &str = "Keep walkable: not for this style";

/// Why J is refused while road style `name`, which has no heights, is
/// chosen.
pub(super) fn walkable_not_for_style(name: &str) -> String {
    format!(
        "Keep walkable is not for road style {name}: it changes no heights, so there is no slope to check."
    )
}

/// Why `[`, `]` and B are refused while road style `name` of radius
/// `radius` is chosen: a style draws its own width.
pub(super) fn style_width(name: &str, radius: u16) -> String {
    let width = u32::from(radius) * 2 + 1;
    format!(
        "Road style {name} draws its own width, square {width}x{width}: [, ] and B shape the brush for terrain and palette roads."
    )
}

/// What finishing a styled road would prepare now: the road it records
/// (or why there is none) and the engine's plan for it (or its refusal).
pub(super) struct StyledPreview {
    pub(super) style: String,
    /// Whether the style places wall pieces (`walls`).
    pub(super) walled: bool,
    pub(super) road: Result<StyledRoad>,
    /// `Ok(None)` while the road has one point: nothing is planned yet.
    pub(super) plan: Result<Option<StyledPlan>>,
}

/// The cells a styled road would change: ground cells it paints on its
/// grid, and cells whose height it changes, each in `[x, y]` order.
#[derive(Clone)]
pub(super) struct StyledPlan {
    pub(super) grid: String,
    pub(super) ground: Vec<[i64; 2]>,
    pub(super) heights: Vec<[i64; 2]>,
    /// The tiles the road's wall places a piece on.
    pub(super) pieces: Vec<[i64; 2]>,
    /// The tiles of existing pieces of the style it turns to join it.
    pub(super) turned: Vec<[i64; 2]>,
    /// Wall tiles that already hold a piece of the style, skipped.
    pub(super) skipped: usize,
    /// New pieces that land on a tile holding another object.
    pub(super) occupied: usize,
}

/// The engine's last plan for a styled road and what it was made for:
/// the status line, the marks, the details and the frame evidence each ask
/// for it, several times a refresh, as `stroke_plan` caches a height
/// stroke's plan.
#[derive(Default)]
pub(super) struct StyledPlans {
    plan: RefCell<Option<(PlanKey, Result<StyledPlan>)>>,
    /// How many plans the engine was asked for.
    pub(super) built: Cell<u64>,
}

/// What a cached plan depends on: the session generation (pauses, a
/// changed World or catalog), the committed revision, the active view, the
/// road's plane and layer, and the road as recorded.
#[derive(Clone, PartialEq, Eq)]
struct PlanKey {
    generation: u64,
    revision: [u8; 32],
    view: (String, i32, [i64; 4]),
    plane: String,
    layer: i32,
    road: StyledRoad,
}

impl Application {
    /// The engine's plan for `styled` on `plane` and `layer`
    /// ([`tilewright_editor_ui::Session::draw_road_changes`]), from the
    /// cache while nothing it depends on changed.
    fn styled_plan(&self, plane: &str, layer: i32, styled: &StyledRoad) -> Result<StyledPlan> {
        let revision = self.session.history().document().revision();
        let (view_plane, view_layer, bounds) = self.session.catalog().view();
        let key = PlanKey {
            generation: self.session.generation(),
            revision,
            view: (view_plane.to_owned(), view_layer, bounds),
            plane: plane.to_owned(),
            layer,
            road: styled.clone(),
        };
        if let Some((cached, plan)) = self.styled_plans.plan.borrow().as_ref()
            && *cached == key
        {
            return plan.clone();
        }
        self.styled_plans
            .built
            .set(self.styled_plans.built.get() + 1);
        let plan = self
            .session
            .draw_road_changes(plane, layer, styled, revision)
            .map(|plan| StyledPlan {
                grid: plan.grid.to_owned(),
                ground: plan.ground.iter().map(|(at, _, _)| *at).collect(),
                heights: plan.heights.iter().map(|(at, _, _)| *at).collect(),
                pieces: plan.walls.pieces.iter().map(|piece| piece.at).collect(),
                turned: plan.walls.reoriented.iter().map(|piece| piece.at).collect(),
                skipped: plan.walls.skipped,
                occupied: plan.walls.occupied,
            })
            .map_err(|error| error.message().to_owned());
        *self.styled_plans.plan.borrow_mut() = Some((key, plan.clone()));
        plan
    }

    /// The chosen road style, when the Road rule draws one, as the catalog
    /// has it.
    pub(super) fn chosen_road_style(&self) -> Option<(&str, &RoadStyle)> {
        if !self.tools.styled_road_rule() {
            return None;
        }
        let name = self.tools.road_style_choice()?.name.as_str();
        let style = self.session.catalog().editing().road_styles.get(name)?;
        Some((name, style))
    }

    /// What finishing the road being drawn with a road style would
    /// prepare; `None` without one.
    pub(super) fn styled_preview(&self) -> Option<StyledPreview> {
        let road = self.tools.road()?;
        let style = self.tools.road_style_choice()?.name.clone();
        let recorded = self
            .tools
            .styled_road(self.committed_world(), self.session.catalog())?;
        let plan = match &recorded {
            Err(reason) => Err(reason.clone()),
            Ok(_) if road.points().len() < 2 => Ok(None),
            Ok(styled) => self
                .styled_plan(road.plane(), road.layer(), styled)
                .map(Some),
        };
        let walled = self
            .session
            .catalog()
            .editing()
            .road_styles
            .get(&style)
            .is_some_and(|found| found.walls.is_some());
        Some(StyledPreview {
            style,
            walled,
            road: recorded,
            plan,
        })
    }

    /// The status line while a styled road is drawn, after its points'
    /// count `points`: the style, its seed, matching by terrain and the
    /// slope check as it records them, then what finishing would change
    /// or why it would change nothing.
    pub(super) fn styled_status(&self, preview: &StyledPreview, points: &str) -> String {
        let mut head = format!("Road style {}", preview.style);
        if let Ok(road) = &preview.road {
            if let Some(seed) = road.seed {
                let _ = write!(head, " (seed {seed})");
            }
            head.push_str(super::by_terrain_words(road.by_terrain));
            if road.check_walkable {
                head.push_str(", kept walkable");
            }
        }
        match &preview.plan {
            Ok(None) => {
                format!(
                    "{head}: {points}; click the next point, Backspace removes it, Esc drops it."
                )
            }
            Ok(Some(plan)) => format!(
                "{head}: {points}, {} to change; Enter builds it, Backspace removes a point, Esc drops it.{}{}",
                changes(plan, preview.walled),
                wall_notes(plan),
                if self.preview_omitted {
                    " Too many cells to preview."
                } else if self.prepared.cell_slots().is_none() {
                    " Preview unavailable for this view."
                } else {
                    ""
                }
            ),
            Err(reason) => format!("{head}: {points}; Enter prepares nothing: {reason}"),
        }
    }

    /// The frame evidence's `road` members of a styled road: the style,
    /// what it records and what it would change, or the refusal.
    pub(super) fn styled_frame(&self, preview: &StyledPreview, record: &mut serde_json::Value) {
        record["style"] = terminal_field(&preview.style).into();
        if let Ok(road) = &preview.road {
            record["heights"] = road.heights.clone().into();
            record["radius"] = serde_json::Value::Null;
            record["seed"] = road.seed.into();
            if road.check_walkable {
                record["check_walkable"] = true.into();
            }
            if road.by_terrain {
                record["by_terrain"] = true.into();
            }
        }
        let plan = self
            .refuse_while_paused()
            .and_then(|()| preview.plan.clone());
        match plan {
            Ok(Some(plan)) => {
                record["ground"] = plan.ground.len().into();
                record["height_changes"] = plan.heights.len().into();
                if preview.walled {
                    record["wall_pieces"] = plan.pieces.len().into();
                    record["turned_pieces"] = plan.turned.len().into();
                    record["skipped_wall_tiles"] = plan.skipped.into();
                    record["occupied_tiles"] = plan.occupied.into();
                    record["first_pieces"] = plan
                        .pieces
                        .iter()
                        .take(8)
                        .copied()
                        .collect::<Vec<_>>()
                        .into();
                    record["turned"] = plan.turned.clone().into();
                }
                record["first"] = plan
                    .ground
                    .iter()
                    .take(8)
                    .copied()
                    .collect::<Vec<_>>()
                    .into();
                record["first_heights"] = plan
                    .heights
                    .iter()
                    .take(8)
                    .copied()
                    .collect::<Vec<_>>()
                    .into();
            }
            Ok(None) => record["refused"] = ROAD_NEEDS_TWO.into(),
            Err(reason) => record["refused"] = terminal_field(&reason).into(),
        }
    }

    /// Terrain mode's road styles, right after the Road rule's row, while
    /// the Road rule is chosen and the catalog has `editing.road_styles`: one
    /// row per style, in name order; choosing one makes Enter record one
    /// `draw_road` with it.
    pub(super) fn road_style_rows(&self, rows: &mut UiRows, ready: bool) {
        if !self.tools.drawing_road() {
            return;
        }
        let chosen = self
            .tools
            .road_style_choice()
            .map(|choice| choice.name.as_str());
        for name in self.session.catalog().editing().road_styles.keys() {
            rows.push((
                format!("Road style: {name}"),
                Some(super::Control::RoadStyle(name.clone())),
                ready,
                chosen == Some(name.as_str()),
            ));
        }
    }

    /// Choose road style `name`: Terrain mode picks cells of its grid's
    /// mask, so another grid clears the selection, and a road drawn with a
    /// terrain keeps its points and gets its one seed now when the style
    /// draws from a palette.
    pub(super) fn choose_road_style(&mut self, name: &str) -> Result<()> {
        self.tools
            .choose_road_style(self.session.catalog(), name)
            .map_err(|error| error.to_string())?;
        self.seed_road()?;
        let grid = self.session.catalog().editing().road_styles[name]
            .grid
            .clone();
        self.view_terrain_grid(grid)
    }

    /// Why Keep walkable does not apply now: a road style without heights
    /// is chosen.
    pub(super) fn walkable_not_for_style(&self) -> Option<String> {
        self.chosen_road_style()
            .filter(|(_, style)| style.heights == RoadHeights::None)
            .map(|(name, _)| walkable_not_for_style(name))
    }

    /// Why the brush keys and rows do not apply now: a road style is
    /// chosen, which draws its own width.
    pub(super) fn brush_held_by_style(&self) -> Option<String> {
        self.chosen_road_style()
            .map(|(name, style)| style_width(name, style.radius))
    }
}

/// What a styled road would change, for its status line: ground cells and
/// heights, and for a walled style its new and turned pieces, as a list
/// ("12 ground cells, 6 heights, 7 wall pieces and 1 turned piece").
fn changes(plan: &StyledPlan, walled: bool) -> String {
    let mut parts = vec![
        count(plan.ground.len(), "ground cell", "ground cells"),
        count(plan.heights.len(), "height", "heights"),
    ];
    if walled {
        parts.push(count(plan.pieces.len(), "wall piece", "wall pieces"));
        parts.push(count(plan.turned.len(), "turned piece", "turned pieces"));
    }
    let last = parts.pop().unwrap_or_default();
    if parts.is_empty() {
        last
    } else {
        format!("{} and {last}", parts.join(", "))
    }
}

/// The status line's notes on a wall: tiles skipped because they already
/// hold one of the style's pieces, and pieces added on top of another
/// object. Empty when there are none.
fn wall_notes(plan: &StyledPlan) -> String {
    let mut notes = String::new();
    if plan.skipped > 0 {
        let _ = write!(
            notes,
            " {} already {} a piece of the style.",
            count(plan.skipped, "wall tile", "wall tiles"),
            if plan.skipped == 1 { "holds" } else { "hold" }
        );
    }
    if plan.occupied > 0 {
        let _ = write!(
            notes,
            " {} on top of other objects.",
            count(plan.occupied, "piece goes", "pieces go")
        );
    }
    notes
}

/// `n` with the singular or plural noun.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The ground cells a styled road would paint, when its preview belongs
/// to the current frame, as the cell keys the stroke overlay marks.
pub(super) fn styled_ground(app: &Application) -> Option<BTreeSet<SelectionKey>> {
    if app.prepared.frame_revision != app.view.frame_revision {
        return None;
    }
    let road = app.tools.road()?;
    let preview = app.styled_preview()?;
    let plan = preview.plan.ok()??;
    Some(
        plan.ground
            .into_iter()
            .map(|[x, y]| SelectionKey::Cell {
                plane: road.plane().into(),
                layer: road.layer(),
                grid: plan.grid.clone(),
                x,
                y,
            })
            .collect(),
    )
}

/// The marks of the heights a styled road would change: Sculpt mode's
/// ringed magenta marks ([`crate::workspace_render::sculpt_overlay`]),
/// above every tile and object, so they differ from the ground cells'
/// white; empty without a styled road or a plan for this frame.
pub(super) fn styled_height_marks(app: &Application) -> Vec<tilewright_scene::Quad> {
    if app.prepared.frame_revision != app.view.frame_revision {
        return Vec::new();
    }
    let Some(Ok(Some(plan))) = app.styled_preview().map(|preview| preview.plan) else {
        return Vec::new();
    };
    crate::workspace_render::sculpt_overlay(
        &app.prepared,
        &plan.heights.into_iter().collect(),
        cell_shape(app),
    )
}

/// The marks of a styled road's wall: green on the tiles it places a
/// piece on, blue on the existing pieces it turns
/// ([`crate::workspace_render::wall_marks`]); empty without a styled road
/// or a plan for this frame.
pub(super) fn styled_wall_marks(app: &Application) -> Vec<tilewright_scene::Quad> {
    if app.prepared.frame_revision != app.view.frame_revision {
        return Vec::new();
    }
    let Some(Ok(Some(plan))) = app.styled_preview().map(|preview| preview.plan) else {
        return Vec::new();
    };
    crate::workspace_render::wall_marks(
        &app.prepared,
        &plan.pieces.into_iter().collect(),
        &plan.turned.into_iter().collect(),
        cell_shape(app),
    )
}
