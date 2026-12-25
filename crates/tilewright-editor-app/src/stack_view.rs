// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Picking within a stack (docs/OFFLINE-PROTOTYPE.md#picking-within-a-stack,
//! `decisions/0024-stack-picking.md`): a click in Select or Move mode lists
//! everything drawn under it at the top of the sidebar, front to back; in
//! Select mode a click on the same spot again selects the next one down;
//! and the selection's outline is drawn over whatever covers it. View state
//! only: nothing is written to the World. The inspector's order rows are
//! here too: they edit the selected object's place in its stack.
use super::{Application, PALETTE_ROW_HEIGHT, ROW_GAP, Result, TEXT_ROW_HEIGHT, UiRows};
use crate::workspace_render::OUTLINE_RESOURCE;
use crate::workspace_ui::{Control, Rect, WorkspaceUi};
use std::collections::{BTreeMap, BTreeSet};
use tilewright_editor_preview::{PixelStack, SelectionKey, loader};
use tilewright_editor_ui::stack_order::{self, Beyond, StackMove};
use tilewright_editor_ui::tools::ToolMode;
use tilewright_editor_ui::{
    Action,
    inspector::{self, SelectionSummary},
};
use tilewright_render_world::{Camera, TextureRef};
use tilewright_scene::{Quad, ResourceId};

/// The most entries the list holds; its count says how many there are.
pub(super) const LISTED: usize = 64;
/// How far from the spot's first click, in logical pixels on each axis, a
/// click is still on the same spot.
pub(super) const SAME_SPOT: u32 = 4;
/// The most and fewest rows the list shows at once; the wheel scrolls the
/// others.
const MOST_ROWS: usize = 6;
const FEWEST_ROWS: usize = 2;
/// The height of the line under the rows, when there are more.
const FOOT_HEIGHT: u32 = 22;
const NOTHING_HERE: &str = "no selectable semantic hit at this pixel";
const NOT_LISTED: &str = "That is no longer drawn at the clicked spot; click the map again.";

/// What decides what is drawn at a pixel besides the clock: the list is
/// kept through a change of the World or of the hidden layers, worked out
/// again at its pixel, and dropped when the pixel shows another place.
#[derive(Clone, PartialEq)]
struct Place {
    camera: Camera,
    bounds: [i64; 4],
    rotation: u8,
}

/// The last clicked spot of the map and what is drawn there.
struct Spot {
    pixel: (u32, u32),
    place: Place,
    world: [u8; 32],
    hidden: BTreeSet<String>,
    stack: PixelStack,
    /// Whether a click here steps down from the selection: a run begins
    /// with a click or a chosen row in Select mode, and an edit that
    /// changed the stack ends it, so the next click starts at the top.
    stepping: bool,
    /// In Move mode, the lowest the sidebar's next row has been under this
    /// spot's list, in logical pixels.
    floor: u32,
}

/// Art a frame draws besides the World's, by resource identity.
type FrameArt = BTreeMap<u64, (TextureRef, loader::Art)>;

/// One generated outline, kept while the quads it outlines stay the same.
#[derive(Default)]
struct Outline {
    of: Vec<Quad>,
    size: (u32, u32),
    width: u32,
    revision: u64,
    quads: Vec<Quad>,
    art: FrameArt,
}

#[derive(Default)]
pub(super) struct StackState {
    spot: Option<Spot>,
    /// The list's first shown row.
    pub(super) scroll: usize,
    /// Whether the next layout scrolls the list to its selected row.
    reveal: bool,
    /// Where the list is laid out, in logical pixels.
    area: Option<Rect>,
    outline: Outline,
}

/// The list's first line: how many are drawn at the spot and, when one of
/// the listed is selected, which.
pub(super) fn heading(selected: Option<usize>, total: usize) -> String {
    match selected {
        Some(index) => format!("Under the click: {} of {total}", index + 1),
        None => format!("Under the click: {total}, front first"),
    }
}

/// The line under the rows `from..from + shown` of `listed`, when they are
/// not all of the `total` there are.
pub(super) fn foot(from: usize, shown: usize, listed: usize, total: usize) -> Option<String> {
    let rows = format!("{}-{} of {listed}, wheel for more", from + 1, from + shown);
    match (shown < listed, total - listed) {
        (false, 0) => None,
        (_, 0) => Some(rows),
        (_, more) => Some(format!(
            "{}-{} of {listed}; {more} more not listed",
            from + 1,
            from + shown
        )),
    }
}

impl Application {
    fn place(&self) -> Place {
        Place {
            camera: self.view.camera,
            bounds: self.view.bounds,
            rotation: self.view.rotation,
        }
    }

    /// A click on the map in Select or Move mode at physical pixel `x, y`:
    /// selects what is in front there, as a pick does, and lists the rest.
    /// In Select mode, a click on the same spot whose stack is still the
    /// same selects the next one down from the selection instead, and after
    /// the last the first again.
    pub(super) fn click_stack(&mut self, x: u32, y: u32) -> Result<()> {
        let stack = self
            .prepared
            .stack(self.view.frame_revision, x, y, LISTED)
            .map_err(|error| error.to_string())?;
        let Some(front) = stack.keys.first().cloned() else {
            self.stack.spot = None;
            return Err(NOTHING_HERE.into());
        };
        let (key, pixel) = match self.step_down(&stack, (x, y)) {
            // The spot stays where its first click was, so a run of clicks
            // cannot drift.
            Some((next, first)) => (next, first),
            None => (front, (x, y)),
        };
        self.stack.spot = Some(Spot {
            pixel,
            place: self.place(),
            world: self.session.world().source_digest(),
            hidden: self.view.hidden_layers.clone(),
            stack,
            stepping: self.tools.mode() == ToolMode::Select,
            floor: 0,
        });
        self.stack.reveal = true;
        self.action(Action::Select {
            generation: self.view.frame_revision,
            key,
        })
    }

    /// The entry below the selection and the spot's own pixel, when a click
    /// at `pixel`, where `stack` is drawn, is on the same spot again.
    fn step_down(
        &self,
        stack: &PixelStack,
        pixel: (u32, u32),
    ) -> Option<(SelectionKey, (u32, u32))> {
        if self.tools.mode() != ToolMode::Select {
            return None;
        }
        let spot = self.stack.spot.as_ref()?;
        let (logical, physical) = (self.ui.logical_size(), self.ui.size);
        let near = |a: u32, b: u32, logical: u32, physical: u32| {
            u64::from(a.abs_diff(b)) * u64::from(logical)
                <= u64::from(SAME_SPOT) * u64::from(physical)
        };
        if !spot.stepping
            || spot.place != self.place()
            || spot.stack != *stack
            || !near(spot.pixel.0, pixel.0, logical.0, physical.0)
            || !near(spot.pixel.1, pixel.1, logical.1, physical.1)
        {
            return None;
        }
        let selected = self.session.selection()?;
        let at = stack.keys.iter().position(|key| key == selected)?;
        let below = stack.keys.iter().cycle().skip(at + 1);
        below
            .take(stack.keys.len())
            .find(|key| self.session.selectable(key))
            .map(|key| (key.clone(), spot.pixel))
    }

    /// Drops the list: the last click was not one that lists.
    pub(super) fn forget_stack(&mut self) {
        self.stack.spot = None;
    }

    /// After the World scene is prepared: an edit, an undo or a layer shown
    /// or hidden works the list out again at its pixel, and a view that
    /// moved, turned, zoomed or changed size drops it. A list is never of
    /// another World than the one shown.
    pub(super) fn refresh_stack(&mut self) {
        let place = self.place();
        let world = self.session.world().source_digest();
        let Some(spot) = &mut self.stack.spot else {
            return;
        };
        if spot.place != place {
            self.stack.spot = None;
            return;
        }
        if spot.world == world && spot.hidden == self.view.hidden_layers {
            return;
        }
        let (x, y) = spot.pixel;
        match self.prepared.stack(self.view.frame_revision, x, y, LISTED) {
            Ok(stack) if stack.total > 0 => {
                // An object that moved within the list stays in sight.
                self.stack.reveal |= stack != spot.stack;
                spot.stepping &= stack == spot.stack;
                spot.stack = stack;
                spot.world = world;
                spot.hidden.clone_from(&self.view.hidden_layers);
            }
            _ => self.stack.spot = None,
        }
    }

    /// What the sidebar lists: the spot's stack when it holds more than one
    /// entry, in the modes whose clicks list it, while the frame shown is
    /// of the session's World.
    pub(super) fn listed_stack(&self) -> Option<&PixelStack> {
        let spot = self.stack.spot.as_ref()?;
        (spot.stack.total > 1
            && self.blocked.is_none()
            && matches!(self.tools.mode(), ToolMode::Select | ToolMode::Move))
        .then_some(&spot.stack)
    }

    /// A row of the list: select what it names, if it is still listed.
    pub(super) fn select_listed(&mut self, key: SelectionKey) -> Result<()> {
        if !self
            .listed_stack()
            .is_some_and(|stack| stack.keys.contains(&key))
            || !self.session.selectable(&key)
        {
            return Err(NOT_LISTED.into());
        }
        // As a click on the map does: an open portal step ends.
        self.tools.cancel();
        self.action(Action::Select {
            generation: self.view.frame_revision,
            key,
        })?;
        let stepping = self.tools.mode() == ToolMode::Select;
        if let Some(spot) = &mut self.stack.spot {
            spot.stepping = stepping;
        }
        Ok(())
    }

    /// The selected object's order rows (ADR 0024, "Draw-order editing"),
    /// in the modes that list the stack: its place in its render layer and
    /// sub-layer on its tile, the moves, and its sub-layer. A move that has
    /// nowhere to go says what holds the object there. No move changes
    /// which rows there are, so they do not shift under the pointer. In
    /// Select mode an object alone in its group has no to-top and to-bottom
    /// rows, and one alone on its tile only the sub-layer; in Move mode the
    /// rows are the same on every tile. A type the catalog does not allow
    /// has no moves.
    pub(super) fn order_rows(&self, rows: &mut UiRows, uid: &str, granted: bool, ready: bool) {
        let Some(place) = stack_order::place(self.session.world(), uid) else {
            return;
        };
        let grouped = place.count > 1 || self.tools.mode() == ToolMode::Move;
        let shared = grouped || place.above != Beyond::Nothing || place.below != Beyond::Nothing;
        if shared {
            let at = place.in_front + 1;
            rows.push((
                format!("Order: {at} of {} from the top", place.count),
                None,
                true,
                false,
            ));
        }
        for to in StackMove::ALL {
            let step = matches!(to, StackMove::Up | StackMove::Down);
            if !granted || !shared || !(grouped || step) {
                continue;
            }
            let can = place.can(to);
            let words = match to {
                StackMove::Up if can => "Order up  PgUp".into(),
                StackMove::Down if can => "Order down  PgDn".into(),
                StackMove::Up | StackMove::Down => place.edge(to),
                StackMove::Top if can => "Order to top  Home".into(),
                StackMove::Bottom if can => "Order to bottom  End".into(),
                StackMove::Top => "At the top of its sub-layer".into(),
                StackMove::Bottom => "At the bottom of its sub-layer".into(),
            };
            rows.push((words, Some(Control::Order(to)), ready && can, false));
        }
        rows.push((
            if granted {
                format!("Edit sub-layer: {}", place.sub_layer)
            } else {
                format!("Sub-layer: {}", place.sub_layer)
            },
            Some(Control::SubLayer),
            ready && granted,
            false,
        ));
    }

    /// Move the selected object within its render layer and sub-layer, as
    /// one saved edit.
    pub(super) fn reorder_selected(&mut self, to: StackMove) -> Result<()> {
        if self.tools.stroking() {
            return Err("finish the brush stroke before changing the order".into());
        }
        let unavailable = self.edit_unavailable()?;
        let inspected = inspector::inspect(
            self.session.world(),
            self.session.catalog(),
            self.session.selection(),
            self.session.generation(),
            self.session.history().document().revision(),
        );
        let action = self
            .tools
            .reorder_action(&inspected, to, unavailable)
            .map_err(|error| error.to_string())?;
        self.action(action)
    }

    /// A row's words and its prototype: what is drawn, its tile, and its
    /// render layer and sub-layer, which stay whole however long the name.
    fn stack_row(&mut self, key: &SelectionKey, width: u32) -> (String, Option<String>) {
        let inspected = inspector::inspect(
            self.session.world(),
            self.session.catalog(),
            Some(key),
            self.session.generation(),
            self.session.history().document().revision(),
        );
        let (name, prototype, suffix) = match inspected.selection {
            Some(SelectionSummary::Object {
                uid, prototype, at, ..
            }) => {
                let object = self.session.world().object(uid);
                let layer = object
                    .and_then(|object| object.layer.as_deref())
                    .unwrap_or("no layer");
                let sub = object.map_or(0, |object| object.sub_layer);
                let at = at.map_or_else(String::new, |[x, y]| format!(" {x},{y}"));
                (
                    prototype.to_owned(),
                    Some(prototype.to_owned()),
                    format!("{at} / {layer} {sub}"),
                )
            }
            Some(SelectionSummary::Cell {
                grid,
                x,
                y,
                prototype,
                ..
            }) => (
                // Drawn without a stored value: a transition drew it.
                prototype.unwrap_or("transition").to_owned(),
                prototype.map(str::to_owned),
                format!(" {x},{y} / {grid} ground"),
            ),
            None => ("gone".into(), None, String::new()),
        };
        let indent = crate::workspace_render::thumbnail_indent(PALETTE_ROW_HEIGHT);
        let text = crate::workspace_render::fit_name(
            &mut self.text,
            &name,
            &suffix,
            width.saturating_sub(indent),
            PALETTE_ROW_HEIGHT,
        );
        (text, prototype)
    }

    /// The list at the top of the sidebar, from logical `y`: its heading,
    /// its rows and, when it has more than it shows, a line that says so.
    /// It takes at most about two fifths of the sidebar, so the inspector
    /// under it stays in reach. Returns the next free row. In Move mode an
    /// object leaves the spot it was clicked at: the list keeps the room it
    /// had, so the Move rows do not shift under a pointer that presses them.
    pub(super) fn stack_rows(&mut self, ui: &mut WorkspaceUi, y: u32) -> u32 {
        let next = self.list_rows(ui, y);
        let moving = self.tools.mode() == ToolMode::Move;
        let Some(spot) = &mut self.stack.spot else {
            return next;
        };
        spot.floor = if moving { next.max(spot.floor) } else { 0 };
        next.max(spot.floor)
    }

    fn list_rows(&mut self, ui: &mut WorkspaceUi, y: u32) -> u32 {
        self.stack.area = None;
        let Some(stack) = self.listed_stack().cloned() else {
            return y;
        };
        let (x, width) = (ui.sidebar_x(), ui.sidebar_width());
        let pitch = PALETTE_ROW_HEIGHT + ROW_GAP;
        let share = ui.logical_height().saturating_sub(y) * 2 / 5 / pitch;
        let shown = usize::try_from(share)
            .unwrap_or(MOST_ROWS)
            .clamp(FEWEST_ROWS, MOST_ROWS)
            .min(stack.keys.len());
        let selected = self
            .session
            .selection()
            .and_then(|key| stack.keys.iter().position(|listed| listed == key));
        let mut from = self.stack.scroll;
        if std::mem::take(&mut self.stack.reveal)
            && let Some(at) = selected
        {
            from = from.min(at).max((at + 1).saturating_sub(shown));
        }
        from = from.min(stack.keys.len() - shown);
        self.stack.scroll = from;
        let row = |y, height| Rect {
            x,
            y,
            width,
            height,
        };
        let mut next = y;
        ui.widget(
            row(next, TEXT_ROW_HEIGHT),
            heading(selected, stack.total),
            None,
            true,
            false,
        );
        next += TEXT_ROW_HEIGHT + ROW_GAP;
        let rows: Vec<_> = stack.keys[from..from + shown]
            .iter()
            .map(|key| {
                let (text, prototype) = self.stack_row(key, width);
                (key.clone(), text, prototype)
            })
            .collect();
        loader::ensure_prototypes(
            self.session.history().document().source(),
            self.session.catalog(),
            self.session.resources(),
            rows.iter()
                .filter_map(|(_, _, prototype)| prototype.as_deref()),
            tilewright_editor_preview::PreviewLimits::default(),
        );
        for (key, text, prototype) in rows {
            let thumbnail = prototype.and_then(|prototype| {
                self.hold(
                    self.session
                        .resources()
                        .prototype_texture(self.session.catalog(), &prototype),
                )
            });
            let (enabled, active) = (
                self.session.selectable(&key),
                self.session.selection() == Some(&key),
            );
            let before = ui.widgets.len();
            ui.widget(
                row(next, PALETTE_ROW_HEIGHT),
                text,
                Some(Control::StackEntry(key)),
                enabled,
                active,
            );
            if ui.widgets.len() > before
                && let Some(widget) = ui.widgets.last_mut()
            {
                widget.thumbnail = thumbnail;
            }
            next += pitch;
        }
        if let Some(text) = foot(from, shown, stack.keys.len(), stack.total) {
            ui.widget(row(next, FOOT_HEIGHT), text, None, true, false);
            next += FOOT_HEIGHT + ROW_GAP;
        }
        self.stack.area = Some(row(y, next - y));
        next + ROW_GAP
    }

    /// The wheel over physical pixel `x, y`, `notches` up when positive:
    /// scrolls the list under the pointer, the sidebar's other rows or the
    /// details.
    pub(super) fn wheel(&mut self, x: u32, y: u32, notches: i32) {
        let list = self
            .stack
            .area
            .is_some_and(|area| self.ui.scale(area).contains(x, y));
        let scroll = if list {
            &mut self.stack.scroll
        } else if self.ui.sidebar.contains(x, y) {
            &mut self.sidebar_scroll
        } else if self.ui.details.contains(x, y) {
            &mut self.details_scroll
        } else {
            return;
        };
        let amount = usize::try_from(notches.unsigned_abs()).unwrap_or(0).min(32);
        *scroll = if notches > 0 {
            scroll.saturating_sub(amount)
        } else {
            scroll.saturating_add(amount)
        };
    }

    /// The scroll positions a pointer's meaning depends on.
    pub(super) fn scrolls(&self) -> [usize; 3] {
        [self.sidebar_scroll, self.details_scroll, self.stack.scroll]
    }

    /// The selection's outline for this frame, over everything of the
    /// World, with the art it draws: around the pixels the selection's own
    /// art covers, whatever covers them. An object's shows in every mode, a
    /// ground cell's in Select mode only, where a click selects it. Worked
    /// out again only when what is drawn of the selection changes.
    pub(super) fn selection_outline(&mut self) -> Result<(Vec<Quad>, FrameArt)> {
        let shown = match self.session.selection() {
            Some(SelectionKey::Object { .. }) => true,
            Some(SelectionKey::Cell { .. }) => self.tools.mode() == ToolMode::Select,
            None => false,
        };
        let Some(key) = self
            .session
            .selection()
            .filter(|_| shown && self.blocked.is_none())
        else {
            return Ok(Default::default());
        };
        let of = self.prepared.quads_of(key);
        // The scene that is shown, which a refused resize leaves at another
        // size than the window.
        let viewport = self.prepared.scene.viewport();
        let size = (viewport.width, viewport.height);
        // One logical pixel, to the nearest whole physical one.
        let logical = self.ui.logical_size().0.max(1);
        let width = (self.ui.size.0.saturating_add(logical / 2) / logical).max(1);
        let kept = &self.stack.outline;
        if kept.of != of || kept.size != size || kept.width != width {
            let silhouette = self
                .prepared
                .silhouette(&of)
                .map_err(|error| error.to_string())?;
            let revision = kept.revision + 1;
            let mut outline = Outline {
                of,
                size,
                width,
                revision,
                ..Outline::default()
            };
            if let Some(silhouette) = silhouette {
                for (band, part) in (0_u64..).zip(crate::workspace_render::outline_bands(
                    &silhouette,
                    size,
                    width,
                )) {
                    let texture = TextureRef {
                        id: ResourceId(OUTLINE_RESOURCE + band),
                        revision,
                        digest: part.digest,
                        width: part.width,
                        height: part.height,
                    };
                    outline.quads.push(crate::workspace_render::outline_quad(
                        &texture, part.left, part.top,
                    ));
                    outline
                        .art
                        .insert(texture.id.0, (texture, std::sync::Arc::new(part.bytes)));
                }
            }
            self.stack.outline = outline;
        }
        // The World's draw order can change under the same art.
        let mut quads = self.stack.outline.quads.clone();
        crate::workspace_render::raise_outline(&self.prepared, &mut quads);
        Ok((quads, self.stack.outline.art.clone()))
    }
}
