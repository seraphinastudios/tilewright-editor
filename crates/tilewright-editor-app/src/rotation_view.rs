// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Turn the view (docs/OFFLINE-PROTOTYPE.md#facings-and-view-rotation,
//! `decisions/0022-facings.md`): the sidebar's View row, which turns an
//! isometric view a quarter turn clockwise per press, so walls and tall
//! objects are seen from each side and objects with a catalog facing draw
//! the art of their facing as seen from there. The turn is view state only,
//! never written to the World: the preview turns the plane before the
//! shared renderer projects it, so drawing, order and picking stay the
//! renderer's, and every tool keeps working in plane tiles.
use super::{Application, Result, UiRows, ViewNote};
use crate::workspace_ui::Control;
use tilewright_editor_ui::SessionPhase;

/// The View row: how far the view is turned, clockwise.
pub(super) fn turn_row(rotation: u8) -> String {
    format!("View: turned {}\u{b0}", u16::from(rotation % 4) * 90)
}

/// The status line after the View row turned the view to `rotation`.
pub(super) fn turned_status(rotation: u8) -> String {
    if rotation.is_multiple_of(4) {
        "View turned back to 0\u{b0}: the World as stored.".into()
    } else {
        format!(
            "View turned {}\u{b0} clockwise. Nothing is written; the View row turns it on.",
            u16::from(rotation % 4) * 90
        )
    }
}

impl Application {
    /// The View row, after the Layers row: only in an isometric view.
    pub(super) fn turn_view_row(&self, rows: &mut UiRows) {
        if !self.turnable() {
            return;
        }
        rows.push((
            turn_row(self.view.rotation),
            Some(Control::TurnView),
            true,
            self.view.rotation != 0,
        ));
    }

    /// Whether the view can turn: the World is drawn isometric.
    fn turnable(&self) -> bool {
        matches!(
            self.session.world().profile().projection,
            tilewright_source::Projection::Isometric { .. }
        )
    }

    /// The View row: turn the view a quarter turn clockwise and draw it
    /// again, as a resize does, so an open draft or portal step stays. A
    /// view that cannot be drawn turned stays as it was, and says so.
    pub(super) fn turn_view(&mut self) -> Result<()> {
        if !self.turnable() {
            return Err("Only an isometric view turns.".into());
        }
        let before = self.view.rotation;
        self.view.rotation = (before + 1) % 4;
        if let Err(reason) = self.reflow() {
            self.view.rotation = before;
            self.reflow()?;
            return Err(format!(
                "The view stays at {}\u{b0}: it cannot be drawn turned. {reason}",
                u16::from(before) * 90
            ));
        }
        self.view_note = Some(ViewNote::Turned(turned_status(self.view.rotation)));
        Ok(())
    }

    /// R, or the Facing button, with a prototype with a catalog `facing`
    /// chosen in Place mode: the next placement's facing turns one step
    /// clockwise. Inert in a blocked session, where R is Reopen.
    pub(super) fn turn_facing(&mut self) -> Result<()> {
        if self.session.status().phase == SessionPhase::Blocked {
            return Err(super::STAMP_BLOCKED.into());
        }
        self.tools
            .turn_facing(self.session.catalog())
            .map_err(|error| error.to_string())
    }
}
