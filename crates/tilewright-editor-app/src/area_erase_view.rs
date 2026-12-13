// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Place mode's area eraser (docs/OFFLINE-PROTOTYPE.md#erasing-objects):
//! with the Erase objects row chosen, a press-drag paints tiles with the
//! brush and the release records one `remove_objects` change
//! ([`tilewright_editor_ui::area_erase`], `decisions/0018-remove-objects.md`).
//! While it is dragged the covered tiles are marked in the brush preview's
//! white, each tile that would lose objects gets a red mark, and the status
//! line counts what would go, by prototype, and the ungranted objects that
//! stay, all from the engine's own plan
//! ([`tilewright_editor_ui::Session::remove_objects_changes`]), the code
//! the dispatch runs, so the preview and the release never disagree.
//! Nothing here writes.
use super::{Application, PreviewLimits, Result, cell_shape, loader, objects_words};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use tilewright_editor_document::terminal_field;
use tilewright_editor_ui::remove_objects::RemovalPlan;
use tilewright_editor_ui::tools::ToolMode;

/// Place mode's Erase objects row, while the palette filter is empty.
pub(super) const ERASE_OBJECTS_ROW: &str = "Erase objects (brush)";
/// The row while the palette filter narrows what a stroke removes.
pub(super) const ERASE_FILTERED_ROW: &str = "Erase objects the filter matches";

/// At most this many prototypes are named in the status line, the rest
/// counted together, as in the engine's summary note.
const NAMED_PROTOS: usize = 8;
/// At most this many filter prototypes are named, the rest counted.
const NAMED_FILTER: usize = 3;

/// The last plan of the running area erase and what it was made for, and
/// how many plans were made: the status line, the marks and the frame
/// evidence all ask for it, several times a frame.
#[derive(Default)]
pub(super) struct ErasePlans {
    plan: RefCell<Option<ErasePlan>>,
    pub(super) built: Cell<u64>,
}

/// Everything the engine's plan depends on: the session generation (it
/// moves with every prepared, cancelled or published change), the
/// committed revision, the active view, the gesture and the hidden layers.
#[derive(Clone, Debug, Eq, PartialEq)]
struct PlanKey {
    generation: u64,
    revision: [u8; 32],
    view: (String, i32, [i64; 4]),
    plane: String,
    layer: i32,
    protos: Option<Vec<String>>,
    expected: [u8; 32],
    cells: Vec<[i64; 2]>,
    /// The hidden render layers the release skips, whose objects stay.
    skip_layers: Option<Vec<String>>,
}

struct ErasePlan {
    key: PlanKey,
    plan: std::result::Result<RemovalPlan, String>,
}

/// "s" unless `count` is 1.
fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// The removals by prototype, in name order: at most [`NAMED_PROTOS`] by
/// name, the rest together, as "2 bush, 1 stone".
fn by_proto(plan: &RemovalPlan) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for removal in &plan.removals {
        *counts.entry(removal.proto.as_str()).or_default() += 1;
    }
    let mut words: Vec<String> = counts
        .iter()
        .take(NAMED_PROTOS)
        .map(|(proto, count)| format!("{count} {proto}"))
        .collect();
    if counts.len() > NAMED_PROTOS {
        let rest: usize = counts.values().skip(NAMED_PROTOS).sum();
        words.push(format!("{rest} of other prototypes"));
    }
    words.join(", ")
}

/// The filter's prototypes: the first [`NAMED_FILTER`], then a count.
fn filter_words(protos: &[String]) -> String {
    let mut words: Vec<String> = protos.iter().take(NAMED_FILTER).cloned().collect();
    if protos.len() > NAMED_FILTER {
        words.push(format!("{} more", protos.len() - NAMED_FILTER));
    }
    words.join(", ")
}

impl Application {
    /// Press with Erase objects chosen: pick the tile under the pointer
    /// through the exact cell mask, as a placement does, begin the area
    /// erase there and keep that frame's cell mask for the drag samples.
    /// The selection stays as it was. Nothing is prepared until release.
    pub(super) fn begin_area_erase(&mut self, x: u32, y: u32) -> Result<()> {
        self.refuse_while_paused()?;
        loader::revalidate(
            self.session.history().document().source(),
            self.session.catalog(),
            self.session.resources(),
            PreviewLimits::default(),
        )
        .map_err(|error| error.to_string())?;
        let frame = self.view.frame_revision;
        let cell = self
            .prepared
            .pick(frame, x, y, true)
            .map_err(|error| error.to_string())?
            .ok_or("no tile under the pointer")?;
        let paused = self.blocked.is_some() || self.edit_paused()?;
        self.tools
            .begin_area_erase(
                self.session.catalog(),
                &cell,
                self.session.history().document().revision(),
                frame,
                paused,
            )
            .map_err(|error| error.to_string())?;
        match self.prepared.mask(frame, true) {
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

    /// The engine's plan for the running area erase's release now, or its
    /// refusal in the engine's words; `None` without one. Kept while
    /// nothing it depends on changes.
    pub(super) fn area_erase_plan(&self) -> Option<std::result::Result<RemovalPlan, String>> {
        let erase = self.tools.area_erase()?;
        let (plane, layer, bounds) = self.session.catalog().view();
        let key = PlanKey {
            generation: self.session.generation(),
            revision: self.session.history().document().revision(),
            view: (plane.to_owned(), layer, bounds),
            plane: erase.plane().to_owned(),
            layer: erase.layer(),
            protos: erase.protos().map(<[String]>::to_vec),
            expected: erase.expected(),
            cells: erase.cells().collect(),
            skip_layers: self.skip_layers(),
        };
        if let Some(cached) = self
            .erase_plans
            .plan
            .borrow()
            .as_ref()
            .filter(|cached| cached.key == key)
        {
            return Some(cached.plan.clone());
        }
        let plan = self
            .session
            .remove_objects_changes(
                &key.plane,
                key.layer,
                &key.cells,
                (key.protos.as_deref(), key.skip_layers.as_deref()),
                key.expected,
            )
            .map_err(|error| error.message().to_owned());
        self.erase_plans
            .built
            .set(self.erase_plans.built.get().saturating_add(1));
        *self.erase_plans.plan.borrow_mut() = Some(ErasePlan {
            key,
            plan: plan.clone(),
        });
        Some(plan)
    }

    /// The status line while an area erase is dragged: the tiles covered,
    /// the filter, and what the release would remove by prototype and the
    /// ungranted objects that stay, or the engine's refusal in its words.
    pub(super) fn area_erase_status(&self) -> Option<String> {
        let erase = self.tools.area_erase()?;
        let plan = self.area_erase_plan()?;
        let mut head = format!(
            "Erasing objects on {} tile{}",
            erase.len(),
            plural(erase.len())
        );
        if let Some(protos) = erase.protos() {
            let _ = write!(head, " (only {})", filter_words(protos));
        }
        let limit = if erase.capped() {
            " Brush limit reached."
        } else {
            ""
        };
        Some(match plan {
            Err(reason) => format!("{head} refused: {reason}.{limit}"),
            Ok(plan) => {
                let mut stay = match plan.ungranted {
                    0 => String::new(),
                    1 => ", 1 not granted stays".to_owned(),
                    count => format!(", {count} not granted stay"),
                };
                // Objects of hidden layers are not drawn, so they stay.
                match plan.hidden {
                    0 => {}
                    1 => stay.push_str(", 1 on a hidden layer stays"),
                    count => {
                        let _ = write!(stay, ", {count} on hidden layers stay");
                    }
                }
                format!(
                    "{head}: {} to remove ({}){stay}; release to apply.{limit}{}",
                    objects_words(plan.removals.len()),
                    by_proto(&plan),
                    // The marks need no cell slots; the white tint does.
                    if self.preview_omitted {
                        " Too many cells to preview."
                    } else if self.prepared.cell_slots().is_none() {
                        " Preview unavailable for this view."
                    } else {
                        ""
                    }
                )
            }
        })
    }

    /// The status line while Erase objects is chosen and nothing is
    /// dragged: what a drag erases, with which brush, or why the filter
    /// lets it erase nothing.
    pub(super) fn area_erase_ready(&self) -> Option<String> {
        if self.tools.mode() != ToolMode::Place || !self.tools.erasing_objects() {
            return None;
        }
        let brush = self.tools.brush();
        let size = format!(
            "{} {}x{}",
            brush.shape.as_str(),
            brush.diameter(),
            brush.diameter()
        );
        Some(match self.tools.area_erase_filter(self.session.catalog()) {
            Ok(None) => {
                format!("Ready. Drag to erase the granted objects under the brush ({size}).")
            }
            Ok(Some(protos)) => format!(
                "Ready. Drag to erase only {} under the brush ({size}): the filter's matches.",
                filter_words(&protos)
            ),
            Err(reason) => format!("Erase objects: {reason}."),
        })
    }

    /// The pinned row's words while Erase objects is chosen.
    pub(super) fn area_erase_pinned(&self) -> String {
        match self.tools.area_erase_filter(self.session.catalog()) {
            Ok(Some(protos)) => format!("Erasing: {}", filter_words(&protos)),
            Ok(None) => "Erasing objects".into(),
            Err(_) => "Erasing: the filter matches none".into(),
        }
    }

    /// The frame evidence's `erase_preview` member while an area erase is
    /// dragged: the tiles covered, the filter, and the plan's counts, or
    /// the refusal.
    pub(super) fn area_erase_frame(&self) -> Option<serde_json::Value> {
        let erase = self.tools.area_erase()?;
        let plan = self.area_erase_plan()?;
        let mut record = serde_json::json!({
            "cells": erase.len(),
            "protos": erase.protos(),
        });
        if erase.capped() {
            record["capped"] = true.into();
        }
        match plan {
            Ok(plan) => {
                let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
                for removal in &plan.removals {
                    *counts.entry(removal.proto.as_str()).or_default() += 1;
                }
                record["removes"] = plan.removals.len().into();
                record["by_proto"] = serde_json::json!(counts);
                record["ungranted"] = plan.ungranted.into();
                // Only while layers hide objects, so other records are unchanged.
                if plan.hidden > 0 {
                    record["hidden"] = plan.hidden.into();
                }
                let tiles: Vec<[i64; 2]> = plan
                    .removals
                    .iter()
                    .map(|removal| removal.at)
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .take(8)
                    .collect();
                record["first"] = tiles.into();
            }
            Err(reason) => record["refused"] = terminal_field(&reason).into(),
        }
        Some(record)
    }
}

/// The running area erase's preview, on the cached prepared cell scene of
/// its own frame: every covered tile in the brush preview's white, through
/// the same cell copies as a terrain stroke, and a red mark
/// ([`crate::workspace_render::removal_marks`]) on each tile the release
/// would remove objects from. Empty without one, or for another frame.
pub(super) fn area_erase_overlay(app: &Application) -> Vec<tilewright_scene::Quad> {
    let Some(erase) = app.tools.area_erase() else {
        return Vec::new();
    };
    if erase.generation() != app.view.frame_revision
        || app.prepared.frame_revision != app.view.frame_revision
    {
        return Vec::new();
    }
    let covered: BTreeSet<[i64; 2]> = erase.cells().collect();
    let mut quads = crate::workspace_render::tile_overlay(&app.prepared, |at| {
        covered
            .contains(&at)
            .then_some(crate::workspace_render::STROKE_PREVIEW_TINT)
    });
    if let Some(Ok(plan)) = app.area_erase_plan() {
        let tiles: BTreeSet<[i64; 2]> = plan.removals.iter().map(|removal| removal.at).collect();
        quads.extend(crate::workspace_render::removal_marks(
            &app.prepared,
            &tiles,
            cell_shape(app),
        ));
    }
    quads
}
