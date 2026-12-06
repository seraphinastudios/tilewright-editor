// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The result preview of a terrain edit: while a brush stroke, a fill or a
//! replace on the transitions' terrain layer is previewed, the derived
//! tiles its release or click would change, drawn as ghosts, each changed
//! tile marked, and the hand overrides in its area that the rules would not
//! draw marked too ([`tilewright_editor_preview::transition_preview`]).
//! The edit is the planner's own output, the cells the release or the
//! click prepares, so the preview and the dispatch never disagree. Nothing
//! here writes.
use super::{Application, cell_shape, stroke_changes};
use crate::workspace_render::{
    TRANSITION_GHOST_TINT, TRANSITION_REMOVED_TINT, transition_marks as marks_overlay,
};
use std::{cell::RefCell, collections::BTreeSet, rc::Rc};
use tilewright_editor_preview::{TerrainEdit, TransitionPreview, transition_preview};
use tilewright_editor_ui::{Action, brush::StrokeTarget};
use tilewright_scene::Quad;

/// The status line's words when the ghosts are left out because the frame
/// would pass the scene limits with them; the marks still show.
pub(super) const GHOSTS_OMITTED: &str =
    " Derived tiles marked, not ghosted: too many for one frame.";

/// The result preview's state: the last plan, how many plans were built,
/// and whether the last composed frame left the ghosts out.
#[derive(Default)]
pub(super) struct TransitionCache {
    plan: RefCell<Option<Rc<TransitionPlan>>>,
    /// How many plans were built: a pointer move that leaves the plan as it
    /// was reuses the last one, what-if plane and resolution included.
    pub(super) built: std::cell::Cell<u64>,
    /// Whether the last composed frame left out the ghosts to stay inside
    /// the scene limits, keeping the marks.
    pub(super) ghosts_omitted: bool,
}

/// Everything a plan depends on: the session generation, the committed
/// revision, the frame and its view, and the edit itself.
#[derive(Clone, Debug, Eq, PartialEq)]
struct PlanKey {
    generation: u64,
    revision: [u8; 32],
    frame: u64,
    bounds: [i64; 4],
    plane: String,
    layer: i32,
    grid: String,
    value: Option<String>,
    cells: Vec<[i64; 2]>,
}

/// One result preview, for one plan.
pub(super) struct TransitionPlan {
    key: PlanKey,
    pub(super) preview: TransitionPreview,
    /// The ghosts: the derived tiles the edit draws, in their own art, and
    /// copies of those it takes away, tinted; or why they cannot be drawn,
    /// when only the marks show.
    pub(super) ghosts: Result<Vec<Quad>, String>,
    /// The change and override marks.
    pub(super) marks: Vec<Quad>,
}

impl TransitionPlan {
    /// How many changed derived tiles get a ghost of their new tile, and
    /// how many are taken away.
    pub(super) fn counts(&self) -> (usize, usize) {
        let ghosted = self
            .preview
            .changes
            .iter()
            .filter(|change| change.after.is_some())
            .count();
        (ghosted, self.preview.changes.len() - ghosted)
    }
}

impl Application {
    /// The terrain edit the running brush stroke's release or the hovered
    /// fill's or replace's click would make on the transitions' terrain
    /// layer, as its planner gives it (the cells that change), with what
    /// else the preview depends on; `None` otherwise, while a road is
    /// drawn, when the frame is not current, or when the frame has no cell
    /// slots, so the stroke preview is unavailable as a whole and the status
    /// line says so.
    fn transition_key(&self) -> Option<PlanKey> {
        if self.tools.road().is_some() || self.prepared.frame_revision != self.view.frame_revision {
            return None;
        }
        let (plane, layer, grid, value, cells) = if let Some(stroke) = self.tools.stroke() {
            let StrokeTarget::Terrain(proto) = stroke.target() else {
                return None;
            };
            let cells = stroke_changes(self)?;
            (
                stroke.plane().to_owned(),
                stroke.layer(),
                stroke.grid().to_owned(),
                proto.clone(),
                cells,
            )
        } else {
            let cells = self.fill_changes()?.to_vec();
            let Action::FillTerrain {
                plane,
                layer,
                grid,
                proto,
                ..
            } = &self.hover.preview.as_ref()?.action
            else {
                return None;
            };
            (plane.clone(), *layer, grid.clone(), proto.clone(), cells)
        };
        let profile = self.session.world().profile();
        let terrain = profile.transitions.as_deref()?.terrain_layer();
        // Asked last: a frame computes its cell slots on first use.
        if profile.ground_layers.get(terrain) != Some(&grid)
            || cells.is_empty()
            || self.prepared.cell_slots().is_none()
        {
            return None;
        }
        Some(PlanKey {
            generation: self.session.generation(),
            revision: self.session.history().document().revision(),
            frame: self.view.frame_revision,
            bounds: self.view.bounds,
            plane,
            layer,
            grid,
            value,
            cells,
        })
    }

    /// The result preview of the edit [`Self::transition_key`] names,
    /// built once per plan and kept while nothing it depends on changes.
    pub(super) fn transition_plan(&self) -> Option<Rc<TransitionPlan>> {
        let key = self.transition_key()?;
        if let Some(plan) = self.transitions.plan.borrow().as_ref()
            && plan.key == key
        {
            return Some(plan.clone());
        }
        let plan = Rc::new(self.build_transition_plan(key)?);
        self.transitions
            .built
            .set(self.transitions.built.get().saturating_add(1));
        *self.transitions.plan.borrow_mut() = Some(plan.clone());
        Some(plan)
    }

    fn build_transition_plan(&self, key: PlanKey) -> Option<TransitionPlan> {
        let world = self.committed_world();
        let preview = transition_preview(
            world,
            key.bounds,
            &TerrainEdit {
                plane: &key.plane,
                layer: key.layer,
                grid: &key.grid,
                value: key.value.as_deref(),
                cells: &key.cells,
            },
        )?;
        let drawn: Vec<(&str, [i64; 2], &str)> = preview
            .changes
            .iter()
            .filter_map(|change| Some((change.grid.as_str(), change.at, change.after.as_deref()?)))
            .collect();
        let taken: BTreeSet<(String, [i64; 2])> = preview
            .changes
            .iter()
            .filter(|change| change.after.is_none())
            .map(|change| (change.grid.clone(), change.at))
            .collect();
        let ghosts = self
            .prepared
            .ghost_quads(
                self.session.world(),
                self.session.catalog(),
                self.session.resources(),
                &drawn,
                TRANSITION_GHOST_TINT,
            )
            .map(|mut quads| {
                quads.extend(self.prepared.tile_copies(&taken, TRANSITION_REMOVED_TINT));
                quads
            })
            .map_err(|error| error.to_string());
        let overrides = preview.overrides.iter().map(|stale| stale.at).collect();
        let marks = marks_overlay(
            &self.prepared,
            &preview.changed_tiles(),
            &overrides,
            cell_shape(self),
        );
        Some(TransitionPlan {
            key,
            preview,
            ghosts,
            marks,
        })
    }

    /// The status line's words on the result preview: nothing while the
    /// ghosts show (or there is no result preview), else why only the
    /// marks show.
    pub(super) fn transition_words(&self) -> String {
        let Some(plan) = self.transition_plan() else {
            return String::new();
        };
        match &plan.ghosts {
            Err(reason) => format!(" Derived tiles marked, not ghosted: {reason}."),
            Ok(ghosts) if !ghosts.is_empty() && self.transitions.ghosts_omitted => {
                GHOSTS_OMITTED.into()
            }
            Ok(_) => String::new(),
        }
    }

    /// The frame evidence's `transition_preview` member while a result
    /// preview shows: how many derived tiles change (and of those, how many
    /// are drawn anew and how many taken away), the stale overrides, the
    /// first changes, and whether only the marks show.
    pub(super) fn transition_frame(&self) -> Option<serde_json::Value> {
        let plan = self.transition_plan()?;
        let (ghosted, removed) = plan.counts();
        let mut record = serde_json::json!({
            "changes": plan.preview.changes.len(),
            "tiles": plan.preview.changed_tiles().len(),
            "drawn": ghosted,
            "removed": removed,
            "overrides": plan.preview.overrides.len(),
            "first": plan.preview.changes.iter().take(8).map(|change| serde_json::json!({
                "grid": change.grid,
                "at": change.at,
                "before": change.before,
                "after": change.after,
            })).collect::<Vec<_>>(),
        });
        let marks_only = match &plan.ghosts {
            Err(reason) => Some(reason.clone()),
            Ok(ghosts) if !ghosts.is_empty() && self.transitions.ghosts_omitted => {
                Some("scene limits".to_owned())
            }
            Ok(_) => None,
        };
        // Only when the ghosts are left out, so every other record keeps
        // its shape.
        if let Some(reason) = marks_only {
            record["marks_only"] = reason.into();
        }
        Some(record)
    }
}

/// The result preview's marks and ghosts ([`transition_marks`],
/// [`transition_ghosts`]) from one look-up of the plan.
pub(super) fn transition_overlays(app: &Application) -> (Vec<Quad>, Vec<Quad>) {
    app.transition_plan().map_or_else(Default::default, |plan| {
        (
            plan.marks.clone(),
            plan.ghosts.as_ref().ok().cloned().unwrap_or_default(),
        )
    })
}

/// The result preview's marks, above every tile and object.
#[cfg(all(test, target_os = "linux"))]
pub(super) fn transition_marks(app: &Application) -> Vec<Quad> {
    app.transition_plan()
        .map_or_else(Vec::new, |plan| plan.marks.clone())
}

/// The result preview's ghosts, each in its tile's place in the World's
/// draw order; empty when there are none or they cannot be drawn.
#[cfg(all(test, target_os = "linux"))]
pub(super) fn transition_ghosts(app: &Application) -> Vec<Quad> {
    app.transition_plan()
        .and_then(|plan| plan.ghosts.as_ref().ok().cloned())
        .unwrap_or_default()
}
