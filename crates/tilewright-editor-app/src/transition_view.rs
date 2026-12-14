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
    /// How many times the planner (`transition_preview`) ran: a plan built
    /// again only because the drawn quads changed (ADR 0023) reuses the
    /// last planner result.
    pub(super) planned: std::cell::Cell<u64>,
    /// Whether the last composed frame left out the ghosts to stay inside
    /// the scene limits, keeping the marks.
    pub(super) ghosts_omitted: bool,
}

/// Everything a plan depends on: the session generation, the committed
/// revision, the frame, the prepared scene and its view, and the edit
/// itself.
#[derive(Clone, Debug, Eq, PartialEq)]
struct PlanKey {
    generation: u64,
    revision: [u8; 32],
    frame: u64,
    /// The prepared scene the ghosts and marks were made from: a resize
    /// prepares the scene again at the same frame generation.
    prepared: u64,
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
    /// The prepared scene's [`scene_epoch`] the ghosts and marks were made
    /// at (ADR 0023): a timed redraw that changes which quads are drawn
    /// makes them again from the same planner result.
    ///
    /// [`scene_epoch`]: tilewright_editor_preview::PreparedPreview::scene_epoch
    epoch: u64,
    pub(super) preview: Rc<TransitionPreview>,
    /// The ghosts: the derived tiles the edit draws, in their own art; or
    /// why they cannot be drawn, when only the marks show. The tinted copies
    /// of the tiles it takes away are made from the frame drawn on each
    /// compose ([`Self::ghosts_and_copies`]).
    pub(super) ghosts: Result<Vec<Quad>, String>,
    /// The derived tiles the edit takes away, `(grid, [x, y])`, on shown
    /// grids.
    taken: BTreeSet<(String, [i64; 2])>,
    /// The change and override marks.
    pub(super) marks: Vec<Quad>,
}

impl TransitionPlan {
    /// The ghosts, then tinted copies of this frame's quads of the tiles
    /// the edit takes away, so a copy of an animated tile shows the frame
    /// now drawn (ADR 0023): an O(quads) filter, with no compile. None when
    /// the ghosts cannot be drawn.
    pub(super) fn ghosts_and_copies(
        &self,
        prepared: &tilewright_editor_preview::PreparedPreview,
    ) -> Result<Vec<Quad>, &str> {
        match &self.ghosts {
            Ok(ghosts) => {
                let mut quads = ghosts.clone();
                quads.extend(prepared.tile_copies(&self.taken, TRANSITION_REMOVED_TINT));
                Ok(quads)
            }
            Err(reason) => Err(reason),
        }
    }

    /// How many changed derived tiles get a ghost of their new tile, and
    /// how many are taken away.
    #[cfg(all(test, target_os = "linux"))]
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
            prepared: self.prepared_scenes,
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
        let epoch = self.prepared.scene_epoch();
        // The planner's result when only the drawn quads changed.
        let mut planned = None;
        if let Some(plan) = self.transitions.plan.borrow().as_ref()
            && plan.key == key
        {
            if plan.epoch == epoch {
                return Some(plan.clone());
            }
            planned = Some(plan.preview.clone());
        }
        let plan = Rc::new(self.build_transition_plan(key, epoch, planned)?);
        self.transitions
            .built
            .set(self.transitions.built.get().saturating_add(1));
        *self.transitions.plan.borrow_mut() = Some(plan.clone());
        Some(plan)
    }

    fn build_transition_plan(
        &self,
        key: PlanKey,
        epoch: u64,
        planned: Option<Rc<TransitionPreview>>,
    ) -> Option<TransitionPlan> {
        let preview = if let Some(preview) = planned {
            preview
        } else {
            self.transitions
                .planned
                .set(self.transitions.planned.get().saturating_add(1));
            Rc::new(transition_preview(
                self.committed_world(),
                key.bounds,
                &TerrainEdit {
                    plane: &key.plane,
                    layer: key.layer,
                    grid: &key.grid,
                    value: key.value.as_deref(),
                    cells: &key.cells,
                },
            )?)
        };
        // A hidden layer's derived tiles get no ghost: its art is not drawn.
        let shown = |grid: &str| !self.view.hidden_layers.contains(grid);
        let drawn: Vec<(&str, [i64; 2], &str)> = preview
            .changes
            .iter()
            .filter(|change| shown(&change.grid))
            .filter_map(|change| Some((change.grid.as_str(), change.at, change.after.as_deref()?)))
            .collect();
        let taken: BTreeSet<(String, [i64; 2])> = preview
            .changes
            .iter()
            .filter(|change| change.after.is_none() && shown(&change.grid))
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
            epoch,
            preview,
            ghosts,
            taken,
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
        match plan.ghosts_and_copies(&self.prepared) {
            Err(reason) => format!(" Derived tiles marked, not ghosted: {reason}."),
            Ok(ghosts) if !ghosts.is_empty() && self.transitions.ghosts_omitted => {
                GHOSTS_OMITTED.into()
            }
            Ok(_) => String::new(),
        }
    }

    /// The frame evidence's `transition_preview` member while a result
    /// preview applies: how many derived tiles change, by kind (`added`
    /// where there was no tile, `replaced`, `removed`), the stale
    /// overrides, the first changes, and what the composed frame shows of
    /// it (`shown`): `ghosts` (ghosts and marks), `marks` (the ghosts left
    /// out, with the `reason`) or `none` (every overlay left out, with the
    /// `reason`). Read after the frame is composed, as the evidence is.
    pub(super) fn transition_frame(&self) -> Option<serde_json::Value> {
        let plan = self.transition_plan()?;
        let count = |kind: fn(&tilewright_editor_preview::DerivedChange) -> bool| {
            plan.preview
                .changes
                .iter()
                .filter(|change| kind(change))
                .count()
        };
        let mut record = serde_json::json!({
            "changes": plan.preview.changes.len(),
            "tiles": plan.preview.changed_tiles().len(),
            "added": count(|c| c.before.is_none()),
            "replaced": count(|c| c.before.is_some() && c.after.is_some()),
            "removed": count(|c| c.after.is_none()),
            "overrides": plan.preview.overrides.len(),
            "first": plan.preview.changes.iter().take(8).map(|change| serde_json::json!({
                "grid": change.grid,
                "at": change.at,
                "before": change.before,
                "after": change.after,
            })).collect::<Vec<_>>(),
        });
        let (shown, reason) = if self.preview_omitted {
            ("none", Some("scene limits".to_owned()))
        } else {
            match plan.ghosts_and_copies(&self.prepared) {
                Err(reason) => ("marks", Some(reason.to_owned())),
                Ok(ghosts) if !ghosts.is_empty() && self.transitions.ghosts_omitted => {
                    ("marks", Some("scene limits".to_owned()))
                }
                Ok(_) => ("ghosts", None),
            }
        };
        record["shown"] = shown.into();
        // Only when something is left out.
        if let Some(reason) = reason {
            record["reason"] = reason.into();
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
            plan.ghosts_and_copies(&app.prepared).unwrap_or_default(),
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
        .and_then(|plan| plan.ghosts_and_copies(&app.prepared).ok())
        .unwrap_or_default()
}
