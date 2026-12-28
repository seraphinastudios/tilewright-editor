// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Place mode's object scatter brush
//! (docs/OFFLINE-PROTOTYPE.md#scattering-objects): with a scatter row
//! chosen, a press-drag paints tiles with the brush and the release records
//! one `scatter_objects` change ([`tilewright_editor_ui::scatter_brush`],
//! `decisions/0026-scatter-objects.md`). While it is dragged the covered
//! tiles are marked as a terrain stroke's and the objects the release would
//! place show in their own art, from the engine's own plan
//! ([`tilewright_editor_ui::Session::scatter_objects_plan`]), so the preview
//! and the release never disagree. Nothing here writes.
use super::look_view::Previewed;
use super::{Application, Fits, PreviewLimits, Result, UiRows, id_row, loader, objects_words};
use crate::workspace_ui::Control;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use tilewright_editor_document::terminal_field;
use tilewright_editor_preview::{GhostError, Ghosted, MAXIMUM_SCATTER_DISTANCE, ObjectScatter};
use tilewright_editor_ui::scatter_brush::ScatterBrush;
use tilewright_editor_ui::scatter_objects::{ScatterPlan, count_words, free_words};
use tilewright_editor_ui::tools::{SCATTER_DENSITIES, ToolMode};
use tilewright_editor_ui::{Action, look_words, placed_object};
use tilewright_scene::Quad;
use tilewright_source::Object;

/// The row under the chosen prototype that scatters it.
pub(super) const SCATTER_ROW: &str = "  Scatter with the brush";

/// The last preview of the running scatter.
#[derive(Default)]
pub(super) struct ScatterCache {
    preview: RefCell<Option<Rc<ScatterPreview>>>,
    /// How many were made: a frame asks for it several times.
    pub(super) built: Cell<u64>,
}

/// What a preview depends on: the session generation and committed
/// revision, the prepared scene, its epoch and its clock, and the gesture, whose
/// settings and seed are fixed and whose tiles only grow.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PreviewKey {
    generation: u64,
    revision: [u8; 32],
    scene: (u64, u64, u64),
    seed: u32,
    cells: usize,
}

/// What the running scatter's release would place, or the refusal in the
/// engine's words.
pub(super) struct ScatterPreview {
    key: PreviewKey,
    /// Its number among those made, from 1.
    pub(super) made: u64,
    pub(super) plan: std::result::Result<ScatterPlan, String>,
    /// The view with the new objects in it, as the release would leave it;
    /// `None` when nothing is placed.
    scene: Option<Previewed>,
}

/// A density as people read it: `20 %`, `0.5 %`.
fn percent(density: u16) -> String {
    match density % 10 {
        0 => format!("{} %", density / 10),
        rest => format!("{}.{rest} %", density / 10),
    }
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

impl Application {
    /// Whether Place mode's brush scatters objects.
    pub(super) fn scattering(&self) -> bool {
        self.tools.mode() == ToolMode::Place && self.tools.object_scatter().is_some()
    }

    /// Press with a scatter chosen: as [`Self::begin_area_erase`], with a
    /// fresh seed from the session's random source, which the gesture and
    /// its action keep.
    pub(super) fn begin_scatter_brush(&mut self, x: u32, y: u32) -> Result<()> {
        self.refuse_while_paused()?;
        loader::revalidate(
            self.session.history().document().source(),
            self.session.catalog(),
            self.session.resources(),
            PreviewLimits::default(),
        )
        .map_err(|error| error.to_string())?;
        if let Some(layer) = self.scatter_hidden() {
            return Err(super::layers_view::hidden_refusal(&layer));
        }
        let frame = self.view.frame_revision;
        let cell = self
            .prepared
            .pick(frame, x, y, true)
            .map_err(|error| error.to_string())?
            .ok_or("no tile under the pointer")?;
        let paused = self.blocked.is_some() || self.edit_paused()?;
        let seed = self
            .session
            .draw_seed()
            .map_err(|error| error.to_string())?;
        self.tools
            .begin_scatter_brush(
                self.session.catalog(),
                &cell,
                seed,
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

    /// The first hidden render layer the chosen scatter would place on.
    fn scatter_hidden(&self) -> Option<String> {
        self.tools
            .scatter_settings(self.session.catalog())
            .ok()?
            .entries
            .iter()
            .find_map(|entry| self.placement_hidden(&entry.proto))
            .map(str::to_owned)
    }

    /// The preview of the running scatter; `None` without one. Kept while
    /// nothing it depends on changes.
    pub(super) fn scatter_preview(&self) -> Option<Rc<ScatterPreview>> {
        let brush = self.tools.scatter_brush()?;
        let key = PreviewKey {
            generation: self.session.generation(),
            revision: self.session.history().document().revision(),
            scene: (
                self.prepared_scenes,
                self.prepared.scene_epoch(),
                self.prepared.clock_millis(),
            ),
            seed: brush.seed(),
            cells: brush.len(),
        };
        if let Some(cached) = self
            .scatter
            .preview
            .borrow()
            .as_ref()
            .filter(|cached| cached.key == key)
        {
            return Some(cached.clone());
        }
        let cells: Vec<[i64; 2]> = brush.cells().collect();
        let plan = self
            .session
            .scatter_objects_plan(
                brush.plane(),
                brush.layer(),
                &cells,
                brush.scatter(),
                brush.seed(),
                brush.expected(),
            )
            .map_err(|error| error.message().to_owned());
        let scene = plan
            .as_ref()
            .ok()
            .filter(|plan| !plan.objects.is_empty())
            .and_then(|plan| Some(self.previewed(&self.scattered(brush, plan)?)));
        let made = self.scatter.built.get() + 1;
        self.scatter.built.set(made);
        let preview = Rc::new(ScatterPreview {
            key,
            made,
            plan,
            scene,
        });
        *self.scatter.preview.borrow_mut() = Some(preview.clone());
        Some(preview)
    }

    /// The view with the running scatter's objects in it, while the scatter
    /// belongs to the frame shown.
    pub(super) fn scatter_scene(&self) -> Option<Rc<Ghosted>> {
        current(self)?;
        self.scatter_preview()?
            .scene
            .as_ref()?
            .as_ref()
            .ok()
            .cloned()
    }

    /// The objects of `plan`, as their inserts write them, and their tiles.
    fn scattered(
        &self,
        brush: &ScatterBrush,
        plan: &ScatterPlan,
    ) -> Option<Vec<(Object, [i64; 2])>> {
        let catalog = self.session.catalog();
        // One object of each entry, as its insert writes it; only the tile
        // differs between those of one entry.
        let kinds = brush
            .scatter()
            .entries
            .iter()
            .map(|entry| {
                let action = Action::Place {
                    plane: brush.plane().to_owned(),
                    layer: brush.layer(),
                    x: 0,
                    y: 0,
                    proto: entry.proto.clone(),
                    facing: None,
                    look: entry.look.clone(),
                    expected: brush.expected(),
                };
                placed_object(catalog, &action).map(|(object, _)| object)
            })
            .collect::<Option<Vec<Object>>>()?;
        plan.objects
            .iter()
            .map(|object| {
                let [x, y] = object.at;
                let mut placed = kinds.get(object.entry)?.clone();
                // A name of its own while it has no uid, so that animations
                // without `sync` do not all show the same frame.
                placed.uid = Some(format!("ghost {x} {y}"));
                Some((placed, object.at))
            })
            .collect()
    }

    /// The status line while a scatter is dragged.
    pub(super) fn scatter_status(&self) -> Option<String> {
        let brush = self.tools.scatter_brush()?;
        let preview = self.scatter_preview()?;
        let head = format!(
            "Scattering over {} tile{}",
            brush.len(),
            plural(brush.len())
        );
        let limit = if brush.capped() {
            " Brush limit reached."
        } else {
            ""
        };
        Some(match &preview.plan {
            Err(reason) => format!("{head}: {reason}.{limit}"),
            Ok(plan) => format!(
                // The kinds last: a narrow window cuts the end off.
                "{head}: {}{}; release to place.{limit}{} {}.",
                objects_words(plan.objects.len()),
                free_words(plan),
                match &preview.scene {
                    Some(Err(GhostError::Art(_))) => " Tiles marked: a picture cannot be used.",
                    Some(Err(GhostError::Room(_))) => " No room to preview them.",
                    _ if self.preview_omitted || self.transitions.ghosts_omitted =>
                        " No room to preview them.",
                    _ => "",
                },
                count_words(brush.scatter(), plan),
            ),
        })
    }

    /// What is scattered: a catalog scatter's name, or the chosen prototype
    /// with its look.
    fn scatter_name(&self) -> Option<String> {
        let chosen = self.tools.object_scatter()?;
        if let Some(name) = &chosen.preset {
            return Some(name.clone());
        }
        let proto = self.tools.placement_choice()?;
        Some(match self.tools.look_choice(self.session.world()) {
            Some(look) => format!("{proto}, {}", look_words(look)),
            None => proto.to_owned(),
        })
    }

    /// The status line while a scatter is chosen and nothing is dragged.
    pub(super) fn scatter_ready(&self) -> Option<String> {
        if !self.scattering() {
            return None;
        }
        let name = self.scatter_name()?;
        if let Some(layer) = self.scatter_hidden() {
            return Some(format!(
                "Layer {layer} is hidden: show it in the Layers list to scatter {name}."
            ));
        }
        let brush = self.tools.brush();
        let chosen = self.tools.object_scatter()?;
        Some(format!(
            "Ready. Drag to scatter {name} ({} {}x{} brush, {}, {} apart).",
            brush.shape.as_str(),
            brush.diameter(),
            brush.diameter(),
            percent(chosen.density),
            chosen.distance,
        ))
    }

    /// The pinned row's words while a scatter is chosen; the look of a
    /// prototype has its own row under it.
    pub(super) fn scatter_pinned(&self) -> String {
        let preset = self
            .tools
            .object_scatter()
            .and_then(|chosen| chosen.preset.as_deref());
        let name = preset.or_else(|| self.tools.placement_choice());
        format!("Scattering: {}", name.unwrap_or_default())
    }

    /// Under the chosen prototype and its looks: the row that scatters it.
    pub(super) fn scatter_prototype_row(&self, rows: &mut UiRows, proto: &str, ready: bool) {
        if self.tools.placement_choice() != Some(proto) {
            return;
        }
        rows.push((
            SCATTER_ROW.into(),
            Some(Control::ScatterObjects(None)),
            ready,
            self.tools
                .object_scatter()
                .is_some_and(|chosen| chosen.preset.is_none()),
        ));
    }

    /// The catalog's scatters (`editing.scatters`) the filter keeps, after
    /// the stamps; nothing when it has none.
    pub(super) fn scatter_preset_rows(&self, rows: &mut UiRows, fits: &mut Fits, ready: bool) {
        let catalog = self.session.catalog();
        let total = catalog.editing().scatters.len();
        if total == 0 {
            return;
        }
        let shown = self.tools.filtered_scatters(catalog);
        rows.push((
            if self.tools.palette_filter().is_empty() {
                "Scatters: drag places".into()
            } else {
                format!("Scatters: {} of {total} match", shown.len())
            },
            None,
            true,
            false,
        ));
        for name in shown {
            let kinds: BTreeSet<&str> = catalog.editing().scatters[name]
                .entries
                .iter()
                .map(|entry| entry.proto.as_str())
                .collect();
            let prefix = format!("{} type{}: ", kinds.len(), plural(kinds.len()));
            id_row(
                rows,
                fits,
                name,
                vec![(prefix, String::new())],
                Some(Control::ScatterObjects(Some(name.to_owned()))),
                ready,
                self.tools
                    .object_scatter()
                    .is_some_and(|chosen| chosen.preset.as_deref() == Some(name)),
            );
        }
    }

    /// The chosen scatter's density and distance, with the brush rows.
    pub(super) fn scatter_setting_rows(&self, rows: &mut UiRows) {
        let Some(chosen) = self.tools.object_scatter() else {
            return;
        };
        let step = |more| Some(Control::ScatterDensity(more));
        rows.push((
            format!("Density: {} of the tiles", percent(chosen.density)),
            None,
            true,
            false,
        ));
        rows.push((
            "Scatter thinner".into(),
            step(false),
            chosen.density > SCATTER_DENSITIES[0],
            false,
        ));
        rows.push((
            "Scatter denser".into(),
            step(true),
            chosen.density < SCATTER_DENSITIES[SCATTER_DENSITIES.len() - 1],
            false,
        ));
        rows.push((
            format!(
                "Distance: at least {} tile{}",
                chosen.distance,
                plural(chosen.distance.into())
            ),
            None,
            true,
            false,
        ));
        rows.push((
            "Closer together".into(),
            Some(Control::ScatterDistance(false)),
            chosen.distance > 1,
            false,
        ));
        rows.push((
            "Further apart".into(),
            Some(Control::ScatterDistance(true)),
            chosen.distance < MAXIMUM_SCATTER_DISTANCE,
            false,
        ));
    }

    /// The scatter rows' controls. They never touch the World.
    pub(super) fn scatter_control(&mut self, control: &Control) -> Result<()> {
        match control {
            Control::ScatterObjects(preset) => self
                .tools
                .choose_object_scatter(self.session.catalog(), preset.as_deref())
                .map_err(|error| error.to_string()),
            Control::ScatterDensity(more) => {
                self.tools.step_scatter_density(*more);
                Ok(())
            }
            Control::ScatterDistance(more) => {
                self.tools.step_scatter_distance(*more);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// The frame evidence's `scatter_preview` member while a scatter is
    /// dragged: its settings, and the plan's counts or the refusal.
    pub(super) fn scatter_frame(&self) -> Option<serde_json::Value> {
        let brush = self.tools.scatter_brush()?;
        let preview = self.scatter_preview()?;
        let scatter: &ObjectScatter = brush.scatter();
        let mut record = serde_json::json!({
            "cells": brush.len(),
            "seed": brush.seed(),
            "density": scatter.density,
            "distance": scatter.distance,
        });
        if brush.capped() {
            record["capped"] = true.into();
        }
        match &preview.plan {
            Ok(plan) => {
                record["places"] = plan.objects.len().into();
                record["blocked"] = plan.blocked.into();
                record["near"] = plan.near.into();
                record["first"] = plan
                    .objects
                    .iter()
                    .take(8)
                    .map(|object| object.at)
                    .collect::<Vec<_>>()
                    .into();
            }
            Err(reason) => record["refused"] = terminal_field(reason).into(),
        }
        Some(record)
    }
}

/// Whether the running scatter belongs to the frame shown.
fn current(app: &Application) -> Option<&ScatterBrush> {
    app.tools.scatter_brush().filter(|brush| {
        brush.generation() == app.view.frame_revision
            && app.prepared.frame_revision == app.view.frame_revision
    })
}

/// The marks of the running scatter: every covered tile, as a terrain
/// stroke's.
pub(super) fn scatter_overlay(app: &Application) -> Vec<Quad> {
    let Some(brush) = current(app) else {
        return Vec::new();
    };
    let covered: BTreeSet<[i64; 2]> = brush.cells().collect();
    crate::workspace_render::tile_overlay(&app.prepared, |at| {
        covered
            .contains(&at)
            .then_some(crate::workspace_render::STROKE_PREVIEW_TINT)
    })
}

/// The objects the running scatter's release would place; empty when they
/// cannot be drawn.
#[cfg(all(test, target_os = "linux"))]
pub(super) fn scatter_ghosts(app: &Application) -> Vec<Quad> {
    app.scatter_scene()
        .map_or_else(Vec::new, |scene| scene.ghosts().copied().collect())
}
