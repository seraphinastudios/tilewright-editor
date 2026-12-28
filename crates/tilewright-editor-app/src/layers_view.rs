// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Show and hide render layers in the view (docs/OFFLINE-PROTOTYPE.md#layers,
//! `decisions/0021-sprite-display.md`, E3): the sidebar's Layers row, which
//! lists one row per render layer of the World profile, each showing or
//! hiding that layer for this session. A hidden layer is view state only,
//! never written to the World: the preview emits none of its terrain or
//! objects, so they are not drawn and not picked. An edit that would write to a hidden layer
//! (placing, stamping, painting its terrain, erasing its objects) is
//! refused, saying which layer to show; a selection on a layer that becomes
//! hidden is cleared.
use super::{Application, Result, UiRows, ViewNote};
use crate::workspace_ui::Control;
use tilewright_editor_preview::SelectionKey;
use tilewright_editor_ui::Action;
use tilewright_editor_ui::tools::ToolMode;

/// The Layers row's session state.
#[derive(Debug, Default)]
pub(super) struct LayersState {
    /// Whether the row lists the render layers' rows.
    pub(super) listed: bool,
    /// Whether the last saved Undo or Redo changed a hidden layer, so the
    /// status line says so.
    pub(super) changed: bool,
}

/// The Layers row, which lists or folds the rows of the render layers:
/// how many of `total` are hidden.
pub(super) fn layers_row(hidden: usize, total: usize) -> String {
    if hidden == 0 {
        "Layers: all shown".into()
    } else {
        format!("Layers: {hidden} of {total} hidden")
    }
}

/// The Layers row of render layer `name`.
pub(super) fn layer_row(name: &str, hidden: bool) -> String {
    format!("{name}: {}", if hidden { "hidden" } else { "shown" })
}

/// Why an edit on hidden render layer `name` is refused.
pub(super) fn hidden_refusal(name: &str) -> String {
    format!(
        "Layer {name} is hidden: show it in the sidebar's Layers list to edit it. Nothing was saved."
    )
}

/// The details line while the render layers `names` are hidden.
pub(super) fn hidden_line(names: &[&str]) -> String {
    format!(
        "Hidden layers, not drawn or picked: {}. The Layers row lists them to show.",
        names.join(", ")
    )
}

impl Application {
    /// The Layers row, with the zone and height toggles in every mode, and
    /// while it is open each render layer's row, in the profile's order.
    pub(super) fn layer_rows(&self, rows: &mut UiRows) {
        let layers = &self.session.world().profile().render_layers;
        if layers.is_empty() {
            return;
        }
        rows.push((
            layers_row(self.view.hidden_layers.len(), layers.len()),
            Some(Control::LayerList),
            true,
            self.layers.listed,
        ));
        if !self.layers.listed {
            return;
        }
        for name in layers {
            let hidden = self.view.hidden_layers.contains(name);
            rows.push((
                layer_row(name, hidden),
                Some(Control::LayerVisibility(name.clone())),
                true,
                !hidden,
            ));
        }
    }

    /// A Layers row: show render layer `name` if it is hidden, else hide
    /// it, and draw the view again. Hiding the layer the selection is on
    /// clears the selection; otherwise the view is drawn again as after a
    /// resize, so an open draft or portal step stays. A view that cannot
    /// be drawn with the layer shown keeps it hidden, and says so.
    pub(super) fn toggle_layer(&mut self, name: &str) -> Result<()> {
        if self
            .session
            .world()
            .profile()
            .render_layer_index(name)
            .is_none()
        {
            return Err(format!("{name} is not a render layer of the profile."));
        }
        let hide = !self.view.hidden_layers.contains(name);
        // The Undo note was about the layers as they were.
        self.layers.changed = false;
        self.set_layer_hidden(name, hide);
        let result = if hide && self.selection_hidden() {
            self.action(Action::ClearSelection)
        } else {
            self.reflow()
        };
        if let Err(reason) = result {
            // Only showing adds to what is drawn, so in practice only
            // showing fails: the layer goes back and the view is drawn as
            // it was.
            self.set_layer_hidden(name, !hide);
            self.reflow()?;
            return Err(format!(
                "Layer {name} stays {}: the view cannot be drawn with it {}. {reason}",
                if hide { "shown" } else { "hidden" },
                if hide { "hidden" } else { "shown" },
            ));
        }
        // The portal badges leave out the objects of hidden layers.
        self.anchor_view = Some(super::AnchorView::of(
            self.session.world(),
            self.session.catalog(),
            &self.view.hidden_layers,
        ));
        self.view_note = Some(ViewNote::Layer(if hide {
            format!("Layer {name} hidden: it is not drawn or picked until shown again.")
        } else {
            format!("Layer {name} shown.")
        }));
        Ok(())
    }

    /// Hides or shows render layer `name` in the view.
    fn set_layer_hidden(&mut self, name: &str, hide: bool) {
        if hide {
            self.view.hidden_layers.insert(name.to_owned());
        } else {
            self.view.hidden_layers.remove(name);
        }
    }

    /// The hidden layers as an area erase's `skip_layers`: in increasing
    /// order, `None` when none is hidden.
    pub(super) fn skip_layers(&self) -> Option<Vec<String>> {
        (!self.view.hidden_layers.is_empty())
            .then(|| self.view.hidden_layers.iter().cloned().collect())
    }

    /// `action` as the desktop records it: an area erase skips the hidden
    /// layers, named in the action itself so it removes the same objects
    /// wherever it is dispatched again.
    pub(super) fn skipping_hidden(&self, action: Action) -> Action {
        match action {
            Action::RemoveObjects {
                plane,
                layer,
                cells,
                protos,
                skip_layers: None,
                expected,
            } => Action::RemoveObjects {
                plane,
                layer,
                cells,
                protos,
                skip_layers: self.skip_layers(),
                expected,
            },
            other => other,
        }
    }

    /// The details line while render layers are hidden, naming them in the
    /// profile's render-layer order.
    pub(super) fn hidden_line(&self) -> String {
        let names: Vec<&str> = self
            .session
            .world()
            .profile()
            .render_layers
            .iter()
            .filter(|name| self.view.hidden_layers.contains(*name))
            .map(String::as_str)
            .collect();
        hidden_line(&names)
    }

    /// Whether the selection is on a hidden layer: an object on a hidden
    /// render layer, or a cell of a hidden ground layer.
    pub(super) fn selection_hidden(&self) -> bool {
        let hidden = &self.view.hidden_layers;
        match self.session.selection() {
            Some(SelectionKey::Object { uid }) => self
                .session
                .world()
                .object(uid)
                .and_then(|object| object.layer.as_deref())
                .is_some_and(|layer| hidden.contains(layer)),
            Some(SelectionKey::Cell { grid, .. }) => hidden.contains(grid),
            None => false,
        }
    }

    /// The render layer of placed prototype `proto`: its grant's.
    fn grant_layer(&self, proto: &str) -> Option<&str> {
        self.session
            .catalog()
            .editing()
            .objects
            .get(proto)
            .map(|grant| grant.layer.as_str())
    }

    /// The hidden render layer the chosen prototype is placed on, for Place
    /// mode's status line.
    pub(super) fn placement_hidden(&self, proto: &str) -> Option<&str> {
        self.grant_layer(proto)
            .filter(|layer| self.view.hidden_layers.contains(*layer))
    }

    /// Terrain mode's status line while the grid it paints is hidden.
    pub(super) fn terrain_hidden_status(&self) -> Option<String> {
        if self.tools.mode() != ToolMode::Terrain {
            return None;
        }
        // A chosen road style paints its own grid, as `refuse_hidden`
        // judges a road by it; anything else paints the view's grid.
        let grid = match self.chosen_road_style() {
            Some((_, style)) => style.grid.as_str(),
            None => self.view.grid.as_deref()?,
        };
        self.view
            .hidden_layers
            .contains(grid)
            .then(|| format!("Layer {grid} is hidden: show it in the Layers list to paint it."))
    }

    /// The first hidden render layer a member of the chosen stamp or copy
    /// would be placed on, for Place mode's status line.
    pub(super) fn stamp_hidden(&self) -> Option<String> {
        let objects = self.tools.stamp_objects(self.session.catalog())?;
        objects
            .iter()
            .find_map(|object| self.placement_hidden(&object.proto))
            .map(str::to_owned)
    }

    /// The refusal of `action` when it would write to a hidden layer: a
    /// placement, stamp or object scatter whose grant's layer is hidden, terrain painted,
    /// filled, scattered or drawn as a road on a hidden ground layer, or an
    /// area erase whose supplied `skip_layers` leaves out a hidden layer.
    /// An erase without one is not refused: it skips the hidden layers
    /// ([`Self::skipping_hidden`]). Selecting, heights, zones, anchors,
    /// Undo and Redo are not refused.
    pub(super) fn refuse_hidden(&self, action: &Action) -> Result<()> {
        let hidden = &self.view.hidden_layers;
        if hidden.is_empty() {
            return Ok(());
        }
        let refuse = |layer: &str| -> Result<()> {
            if hidden.contains(layer) {
                Err(hidden_refusal(layer))
            } else {
                Ok(())
            }
        };
        match action {
            Action::Place { proto, .. } => self.grant_layer(proto).map_or(Ok(()), refuse),
            Action::PlaceObjects { objects, .. } => objects
                .iter()
                .filter_map(|object| self.grant_layer(&object.proto))
                .try_for_each(refuse),
            Action::ScatterObjects { scatter, .. } => scatter
                .entries
                .iter()
                .filter_map(|entry| self.grant_layer(&entry.proto))
                .try_for_each(refuse),
            Action::Paint { grid, .. }
            | Action::PaintStroke { grid, .. }
            | Action::FillTerrain { grid, .. }
            | Action::ScatterTerrain { grid, .. } => refuse(grid),
            Action::DrawRoad { style, .. } => self
                .session
                .catalog()
                .editing()
                .road_styles
                .get(style)
                .map_or(Ok(()), |style| refuse(&style.grid)),
            // A supplied skip list must skip every hidden layer, or the
            // erase would remove objects the view does not draw.
            Action::RemoveObjects {
                skip_layers: Some(skipped),
                ..
            } => hidden
                .iter()
                .find(|layer| !skipped.contains(*layer))
                .map_or(Ok(()), |layer| Err(hidden_refusal(layer))),
            _ => Ok(()),
        }
    }

    /// What the hidden layers hold on the view's plane and spatial layer:
    /// each chunk's objects on a hidden render layer and its grids of hidden
    /// ground layers, to tell whether an Undo or Redo changed a hidden
    /// layer. Empty while no layer is hidden.
    pub(super) fn hidden_content(&self) -> Vec<HiddenChunk> {
        let hidden = &self.view.hidden_layers;
        if hidden.is_empty() {
            return Vec::new();
        }
        let world = self.session.world();
        let grids: Vec<usize> = world
            .profile()
            .ground_layers
            .iter()
            .enumerate()
            .filter(|(_, grid)| hidden.contains(*grid))
            .map(|(index, _)| index)
            .collect();
        let Some(plane) = world.planes().get(&self.view.plane) else {
            return Vec::new();
        };
        plane
            .chunks
            .iter()
            .filter(|(key, _)| key.0 == self.view.layer)
            .map(|(key, chunk)| HiddenChunk {
                key: *key,
                objects: chunk
                    .objects
                    .iter()
                    .filter(|object| object.layer.as_ref().is_some_and(|l| hidden.contains(l)))
                    .cloned()
                    .collect(),
                grids: grids
                    .iter()
                    .map(|index| chunk.ground.get(*index).cloned())
                    .collect(),
            })
            .filter(|chunk| !chunk.objects.is_empty() || chunk.grids.iter().any(Option::is_some))
            .collect()
    }
}

/// One chunk's content on hidden layers ([`Application::hidden_content`]).
#[derive(Debug, PartialEq)]
pub(super) struct HiddenChunk {
    key: (i32, i64, i64),
    objects: Vec<tilewright_source::Object>,
    grids: Vec<Option<tilewright_source::Grid>>,
}

/// The status line's addition after an Undo or Redo that changed a hidden
/// layer.
pub(super) const HIDDEN_CHANGED: &str = " It changed a hidden layer: the Layers list shows it.";
