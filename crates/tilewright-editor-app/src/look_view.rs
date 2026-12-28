// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Looks (docs/OFFLINE-PROTOTYPE.md#looks, `decisions/0025-looks.md`):
//! Place mode's preview of the object a click would put down, drawn in its
//! own art where the pointer is; the choice of its look, for a prototype
//! with variants; and the selected object's look in the inspector. World
//! picks every variant ([`tilewright_source::World::object_variant`]), so
//! the preview shows what the compiler will write.
use super::{Application, Fits, ROW_GAP, Rect, Result, TEXT_ROW_HEIGHT, UiRows, id_row};
use crate::workspace_render::PLACE_GHOST_TINT;
use crate::workspace_ui::{Control, WorkspaceUi};
use std::cell::RefCell;
use std::rc::Rc;
use tilewright_editor_preview::{GhostError, Ghosted, PreviewLimits, SelectionKey};
use tilewright_editor_ui::inspector::{self, Inspector};
use tilewright_editor_ui::tools::{self, ToolMode};
use tilewright_editor_ui::{Action, SessionPhase, look_words, placed_object};
use tilewright_scene::Quad;
use tilewright_source::{DEFAULT_MIX, Object, VariantChoice};

/// The status line's words when the hovered tile is only marked.
pub(super) const GHOST_OMITTED: &str = " Tile marked: no room to preview the object.";
/// The same when the frame has no room for the mark either.
pub(super) const GHOST_AND_MARK_OMITTED: &str = " No room to preview the object.";
/// The same when the object has no picture that can be drawn.
pub(super) const GHOST_BROKEN: &str = " Tile marked: its picture cannot be used.";

/// The fewest characters the status line leaves of a long look's name, the
/// dots in its middle included.
const LEAST_NAME: usize = 11;

/// The last preview of a placement.
#[derive(Default)]
pub(super) struct PlaceCache {
    ghost: RefCell<Option<Rc<PlaceGhost>>>,
    /// How many were made: a pointer that stays on its tile reuses one.
    pub(super) built: std::cell::Cell<u64>,
    /// What a click on the hovered tile meant when the last change was
    /// saved ([`Application::place_key`]): until it means something else,
    /// the status line keeps the words of the change.
    saved: RefCell<Option<Action>>,
}

/// What a click would put down, for one hovered tile of one frame.
pub(super) struct PlaceGhost {
    action: Action,
    /// Its number among those made, from 1.
    pub(super) made: u64,
    /// The prepared scene it was made from, and that scene's clock.
    prepared: (u64, u64),
    pub(super) tile: SelectionKey,
    /// The variant the object would have there, for a prototype with some.
    pub(super) variant: Option<String>,
    /// The view with the object in it, as the click would leave it; or why
    /// it cannot be drawn, when only its tile is marked.
    pub(super) scene: Previewed,
}

/// The view with previewed objects in it, or why they cannot be drawn.
pub(super) type Previewed = std::result::Result<Rc<Ghosted>, GhostError>;

/// `look` in words, as [`look_words`], split before the id that tells it
/// from the others.
fn look_parts(look: Option<&VariantChoice>) -> (&'static str, &str) {
    match look {
        None => ("mix ", DEFAULT_MIX),
        Some(VariantChoice::Mix(id)) => ("mix ", id),
        Some(VariantChoice::Variant(id)) => ("always ", id),
    }
}

/// Pushes a row that says `prefix`, then the id of a look, which is elided
/// in the middle when it is long: ids that start alike stay apart.
fn look_id_row(
    (rows, fits): (&mut UiRows, &mut Fits),
    (prefix, id): (String, &str),
    control: Option<Control>,
    (enabled, active): (bool, bool),
) {
    let variants = vec![(prefix, String::new())];
    id_row(rows, fits, id, variants, control, enabled, active);
}

/// Why an object has the variant it has: `picked by mix default`.
fn reason(look: Option<&VariantChoice>) -> String {
    match look {
        Some(VariantChoice::Variant(_)) => "fixed".into(),
        mix => format!("picked by {}", look_words(mix)),
    }
}

impl Application {
    /// Whether Place mode puts one object down: the hovered tile then shows
    /// it. As for a stamp ([`Self::stamping`]), not while the click means
    /// something else, such as applying an edited text draft.
    pub(super) fn placing(&self) -> bool {
        self.tools.mode() == ToolMode::Place
            && !self.tools.stamp_chosen()
            && !self.tools.erasing_objects()
            && self.tools.object_scatter().is_none()
            && !self.tools.portal_picking()
            && (!self.tools.draft_edited() || self.tools.filter_focused())
            && self.tools.capture_gesture().is_none()
            && self
                .tools
                .placement_choice()
                .is_some_and(|proto| self.placement_hidden(proto).is_none())
    }

    /// What a click on the hovered tile means, whatever the World's
    /// revision; `None` without a hovered tile, or when it places no object.
    pub(super) fn place_key(&self) -> Option<Action> {
        if !self.placing() {
            return None;
        }
        let (_, cell) = self.hover.cell.as_ref()?;
        self.tools
            .place_action(self.session.catalog(), cell, [0; 32], false)
            .ok()
    }

    /// Keeps the words of a change just saved while a click still means
    /// `key`, as it did before the change.
    pub(super) fn keep_saved_words(&self, key: Option<Action>) {
        *self.place.saved.borrow_mut() = key;
    }

    /// Whether the status line still says the last saved change.
    fn saved_words_stand(&self) -> bool {
        let mut saved = self.place.saved.borrow_mut();
        // While the frame is made again no tile is hovered.
        if let Some(key) = self.place_key()
            && saved.as_ref() != Some(&key)
        {
            *saved = None;
        }
        saved.is_some() && self.session.status().applied == Some(true)
    }

    /// The object a click on the hovered tile would put down; `None`
    /// without a hovered tile of the current frame, or while nothing can be
    /// placed. Made once per tile, frame and choice.
    pub(super) fn place_ghost(&self) -> Option<Rc<PlaceGhost>> {
        let (frame, cell) = self.hover.cell.as_ref()?;
        if *frame != self.view.frame_revision
            || self.prepared.frame_revision != self.view.frame_revision
            || !self.placing()
            || self.blocked.is_some()
            || !self.session.can_edit()
        {
            return None;
        }
        let document = self.session.history().document();
        let catalog = self.session.catalog();
        let action = self
            .tools
            .place_action(catalog, cell, document.revision(), false)
            .ok()?;
        let prepared = (self.prepared_scenes, self.prepared.clock_millis());
        if let Some(ghost) = self.place.ghost.borrow().as_ref()
            && ghost.action == action
            && ghost.prepared == prepared
            && ghost.tile == *cell
        {
            return Some(ghost.clone());
        }
        let (object, tile) = placed_object(catalog, &action)?;
        let world = self.session.world();
        let variant = world
            .object_variant(&object, self.view.layer, tile)
            .map(|variant| variant.id.clone());
        let scene = self.previewed(&[(object, tile)]);
        self.place.built.set(self.place.built.get() + 1);
        let ghost = Rc::new(PlaceGhost {
            action,
            made: self.place.built.get(),
            prepared,
            tile: cell.clone(),
            variant,
            scene,
        });
        *self.place.ghost.borrow_mut() = Some(ghost.clone());
        Some(ghost)
    }

    /// The view with `objects` in it, as placing them would leave it.
    pub(super) fn previewed(&self, objects: &[(Object, [i64; 2])]) -> Previewed {
        self.prepared
            .object_ghosts(
                self.session.history().document().source(),
                self.session.world(),
                self.session.catalog(),
                self.session.resources(),
                &self.view,
                objects,
                PLACE_GHOST_TINT,
                PreviewLimits::default(),
            )
            .map(Rc::new)
    }

    /// The scene shown for the view's own while a click or a scatter's
    /// release would put objects down; `None` when they cannot be drawn.
    pub(super) fn preview_scene(&self) -> Option<Rc<Ghosted>> {
        match self.place_ghost() {
            Some(ghost) => ghost.scene.as_ref().ok().cloned(),
            None => self.scatter_scene(),
        }
    }

    /// The first clock after `clock` at which the view, with the objects a
    /// click or a release would put down, looks different.
    pub(super) fn next_change(&self, clock: u64) -> Option<u64> {
        let placed = self
            .preview_scene()
            .and_then(|scene| scene.next_change(clock));
        self.prepared
            .next_change(clock)
            .into_iter()
            .chain(placed)
            .min()
    }

    /// The status line over a tile, for a prototype with variants: how the
    /// object would look there, and why. Not right after a saved change,
    /// whose note or warning stands until the pointer reaches another tile
    /// or something else is chosen.
    pub(super) fn place_status(&self) -> Option<String> {
        if self.saved_words_stand() {
            return None;
        }
        let ghost = self.place_ghost()?;
        let Action::Place {
            x, y, proto, look, ..
        } = &ghost.action
        else {
            return None;
        };
        let variant = ghost.variant.as_ref()?;
        let omitted = match &ghost.scene {
            _ if self.preview_omitted => GHOST_AND_MARK_OMITTED,
            Err(GhostError::Art(_)) => GHOST_BROKEN,
            Err(GhostError::Room(_)) => GHOST_OMITTED,
            Ok(_) if self.transitions.ghosts_omitted => GHOST_OMITTED,
            Ok(_) => "",
        };
        Some(format!(
            "{proto} at ({x}, {y}) looks like {variant}, {}; click to place{}.{omitted}",
            reason(look.as_ref()),
            self.filtered_out(proto)
        ))
    }

    /// The status line's words `status`, fitted to its row. Over a tile, what
    /// [`Self::place_status`] says gives up the tile and the reason before
    /// anything else, then the middle of a long name, and then the words
    /// after it, when they would leave too little of the name.
    pub(super) fn fit_place_status(&mut self, status: String, width: u32, height: u32) -> String {
        if crate::workspace_render::fits(&mut self.text, &status, width, height)
            || self.place_status().as_ref() != Some(&status)
        {
            return status;
        }
        let Some(ghost) = self.place_ghost() else {
            return status;
        };
        let (Action::Place { proto, .. }, Some(variant)) = (&ghost.action, &ghost.variant) else {
            return status;
        };
        let end = status.find("; click to place").unwrap_or(status.len());
        let prefix = format!("{proto} looks like ");
        let least = prefix.len() + variant.len().min(LEAST_NAME);
        for end in [&status[end..], "; click to place."] {
            let parts = (&*prefix, variant.as_str(), end);
            let text = crate::workspace_render::fit_between(&mut self.text, parts, width, height);
            if text.ends_with(end) && text.len() >= least + end.len() {
                return text;
            }
        }
        let parts = (&*prefix, variant.as_str(), "");
        crate::workspace_render::fit_between(&mut self.text, parts, width, height)
    }

    /// With a prototype with variants chosen, under the placing row: the
    /// look the next placement gets, a button that goes to the next one as
    /// V does. Like a facing it never touches the World. Returns the next
    /// free row.
    pub(super) fn look_row(&mut self, ui: &mut WorkspaceUi, y: u32) -> u32 {
        let Some(look) = self.tools.look_choice(self.session.world()) else {
            return y;
        };
        let width = ui.sidebar_width();
        let (kind, id) = look_parts(look);
        let parts = (&*format!("Look: {kind}"), id, "  V");
        let text =
            crate::workspace_render::fit_between(&mut self.text, parts, width, TEXT_ROW_HEIGHT);
        ui.widget(
            Rect {
                x: ui.sidebar_x(),
                y,
                width,
                height: TEXT_ROW_HEIGHT,
            },
            text,
            Some(Control::LookNext),
            self.session.status().phase != SessionPhase::Blocked,
            false,
        );
        y + TEXT_ROW_HEIGHT + ROW_GAP
    }

    /// The looks of the chosen prototype `proto`, under its row in the
    /// palette, so no row above the pointer moves when it is chosen.
    pub(super) fn look_rows(&self, rows: &mut UiRows, fits: &mut Fits, proto: &str, ready: bool) {
        if self.tools.placement_choice() != Some(proto) {
            return;
        }
        let world = self.session.world();
        let Some(chosen) = self.tools.look_choice(world) else {
            return;
        };
        for look in tools::looks(world, proto) {
            let active = chosen == look.as_ref();
            let (kind, id) = look_parts(look.as_ref());
            let control = Control::Look {
                proto: proto.to_owned(),
                look: look.clone(),
            };
            look_id_row(
                (rows, fits),
                (format!("  {kind}"), id),
                Some(control),
                (ready, active),
            );
        }
    }

    /// V, or the Look button: the next look of the chosen prototype.
    pub(super) fn next_look(&mut self) -> Result<()> {
        if self.session.status().phase == SessionPhase::Blocked {
            return Err(LOOK_BLOCKED.into());
        }
        self.tools
            .next_look(self.session.world())
            .map_err(|error| error.to_string())
    }

    /// The selected object's look: the variant it has now and why, and,
    /// opened, each look it can be given.
    pub(super) fn object_look_rows(
        &self,
        (rows, fits): (&mut UiRows, &mut Fits),
        inspected: &Inspector<'_>,
        (uid, proto): (&str, &str),
        changeable: bool,
    ) {
        let Some(look) = inspected.look else {
            return;
        };
        let now = ("Look now: ".into(), look.variant);
        look_id_row((rows, fits), now, None, (true, false));
        match look_parts(look.choice) {
            ("always ", _) => {
                rows.push(("Fixed: stays when moved".into(), None, true, false));
            }
            (kind, id) => {
                let by = (format!("For this tile by {kind}"), id);
                look_id_row((rows, fits), by, None, (true, false));
            }
        }
        if !changeable {
            rows.push((
                if self.session.catalog().editable() {
                    "Change look: not allowed"
                } else {
                    "Change look: only shown here"
                }
                .into(),
                None,
                false,
                false,
            ));
            return;
        }
        let ready = self.blocked.is_none() && self.session.can_edit();
        let open = self.tools.look_list_open(uid);
        rows.push((
            if open {
                "Change look: hide the list"
            } else {
                "Change look"
            }
            .into(),
            Some(Control::ObjectLooks),
            true,
            open,
        ));
        if !open {
            return;
        }
        for choice in tools::looks(self.session.world(), proto) {
            let active = look.choice == choice.as_ref();
            let (kind, id) = look_parts(choice.as_ref());
            let control = Control::ObjectLook {
                proto: proto.to_owned(),
                look: choice.clone(),
            };
            look_id_row(
                (rows, fits),
                (format!("  {kind}"), id),
                Some(control),
                (ready, active),
            );
        }
    }

    /// The controls of both: Place mode's look and the selected object's.
    pub(super) fn look_control(&mut self, control: Control) -> Result<()> {
        match control {
            Control::LookNext => self.next_look(),
            Control::Look { proto, look } => {
                if self.tools.placement_choice() != Some(proto.as_str()) {
                    return Err("Choose the type in the palette first.".into());
                }
                self.tools
                    .choose_look(self.session.world(), look)
                    .map_err(|error| error.to_string())
            }
            Control::ObjectLooks | Control::ObjectLook { .. } => {
                let inspected = inspector::inspect(
                    self.session.world(),
                    self.session.catalog(),
                    self.session.selection(),
                    self.session.generation(),
                    self.session.history().document().revision(),
                );
                let Control::ObjectLook { look, .. } = control else {
                    return self
                        .tools
                        .toggle_look_list(&inspected)
                        .map_err(|error| error.to_string());
                };
                // The marked row is the look it has: nothing to change.
                let same = |now: inspector::Look<'_>| now.choice == look.as_ref();
                if inspected.look.is_some_and(same) {
                    return Ok(());
                }
                let paused = self.edit_unavailable()?;
                let action = self
                    .tools
                    .look_action(&inspected, look, paused)
                    .map_err(|error| error.to_string())?;
                self.action(action)
            }
            _ => Ok(()),
        }
    }
}

/// The refusal of the Look control in a blocked session.
const LOOK_BLOCKED: &str = "Editing is blocked: nothing can be placed, so the look stays as it is.";

/// The preview's tile mark: the hovered tile, marked as a stamp's are.
pub(super) fn place_mark(app: &Application) -> Vec<Quad> {
    app.place_ghost().map_or_else(Vec::new, |ghost| {
        crate::workspace_render::stroke_overlay(
            &app.prepared,
            &std::iter::once(ghost.tile.clone()).collect(),
        )
    })
}

/// The preview's own quads; empty when it cannot be drawn.
#[cfg(all(test, target_os = "linux"))]
pub(super) fn place_quads(app: &Application) -> Vec<Quad> {
    app.place_ghost()
        .and_then(|ghost| Some(ghost.scene.as_ref().ok()?.ghosts().copied().collect()))
        .unwrap_or_default()
}
