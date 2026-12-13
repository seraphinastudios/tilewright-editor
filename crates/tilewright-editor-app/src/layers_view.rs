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
use std::collections::BTreeSet;
use tilewright_editor_preview::SelectionKey;
use tilewright_editor_ui::Action;
use tilewright_editor_ui::tools::ToolMode;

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

/// The details line while render layers are hidden.
pub(super) fn hidden_line(hidden: &BTreeSet<String>) -> String {
    let names: Vec<&str> = hidden.iter().map(String::as_str).collect();
    format!(
        "Hidden layers, not drawn or picked: {}. The Layers row lists them to show.",
        names.join(", ")
    )
}

impl Application {
    /// The Layers row, last in every mode so no other row moves, and
    /// while it is open each render layer's row, in the profile's order.
    /// Left out while the Place palette filter narrows the palette, so the
    /// filter's matches stay in view when it pulls the scroll back.
    pub(super) fn layer_rows(&self, rows: &mut UiRows) {
        let layers = &self.session.world().profile().render_layers;
        let filtering =
            self.tools.mode() == ToolMode::Place && !self.tools.palette_filter().is_empty();
        if layers.is_empty() || filtering {
            return;
        }
        rows.push((
            layers_row(self.view.hidden_layers.len(), layers.len()),
            Some(Control::LayerList),
            true,
            self.layers_listed,
        ));
        if !self.layers_listed {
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
    /// clears the selection. A view that cannot be drawn with the layer
    /// shown keeps it hidden, and says so.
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
        if hide {
            self.view.hidden_layers.insert(name.to_owned());
        } else {
            self.view.hidden_layers.remove(name);
        }
        let result = if hide && self.selection_hidden() {
            self.action(Action::ClearSelection)
        } else {
            self.rebuild()
        };
        if let Err(reason) = result {
            // Only showing adds to what is drawn, so only showing can fail:
            // the layer stays hidden and the view is drawn as it was.
            if hide {
                self.view.hidden_layers.remove(name);
            } else {
                self.view.hidden_layers.insert(name.to_owned());
            }
            self.rebuild()?;
            return Err(format!(
                "Layer {name} stays {}: the view cannot be drawn with it {}. {reason}",
                if hide { "shown" } else { "hidden" },
                if hide { "hidden" } else { "shown" },
            ));
        }
        self.view_note = Some(ViewNote::Layer(if hide {
            format!("Layer {name} hidden: it is not drawn or picked until shown again.")
        } else {
            format!("Layer {name} shown.")
        }));
        Ok(())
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

    /// The refusal of `action` when it would write to a hidden layer: a
    /// placement or stamp whose grant's layer is hidden, terrain painted,
    /// filled, scattered or drawn as a road on a hidden ground layer, or an
    /// area erase that would remove objects of a hidden layer. Selecting,
    /// heights, zones, anchors, Undo and Redo are not refused.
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
            Action::RemoveObjects {
                plane,
                layer,
                cells,
                protos,
                ..
            } => self
                .hidden_removal(plane, *layer, cells, protos.as_deref())
                .map_or(Ok(()), |layer| Err(hidden_refusal(&layer))),
            _ => Ok(()),
        }
    }

    /// The first hidden render layer an area erase over `cells` would
    /// remove a granted object of (`protos` narrowing them), if any.
    fn hidden_removal(
        &self,
        plane: &str,
        layer: i32,
        cells: &[[i64; 2]],
        protos: Option<&[String]>,
    ) -> Option<String> {
        let world = self.session.world();
        let chunks = &world.planes().get(plane)?.chunks;
        let granted = &self.session.catalog().editing().objects;
        let side = i64::from(tilewright_source::CHUNK_SIZE);
        cells.iter().find_map(|[x, y]| {
            let chunk = chunks.get(&(layer, x.div_euclid(side), y.div_euclid(side)))?;
            let local = [
                u16::try_from(x.rem_euclid(side)).ok()?,
                u16::try_from(y.rem_euclid(side)).ok()?,
            ];
            chunk
                .objects
                .iter()
                .filter(|object| object.at == Some(local))
                .filter(|object| granted.contains_key(&object.proto))
                .filter(|object| protos.is_none_or(|protos| protos.contains(&object.proto)))
                .find_map(|object| {
                    object
                        .layer
                        .as_ref()
                        .filter(|layer| self.view.hidden_layers.contains(*layer))
                        .cloned()
                })
        })
    }
}
