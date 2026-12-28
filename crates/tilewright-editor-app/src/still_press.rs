// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A press under a still pointer (`decisions/0024-stack-picking.md`, "A
//! still pointer"). A press can move the rows of a panel, so the next one at
//! the same place can meet a row that nobody chose. Such a press is refused
//! when it would save something, open a text draft or close the open one.
use super::Application;
use super::stack_view::SAME_SPOT;
use crate::workspace_ui::{Control, Hit};

/// What a refused press says.
pub(super) const ROWS_MOVED: &str =
    "The rows moved under the pointer, so this press did nothing. Look, then press again.";

/// The last press on a panel, until the pointer leaves its place or the
/// wheel turns.
pub(super) struct LastPress {
    /// In physical pixels.
    at: (u32, u32),
    /// The row that the last press which was not refused met.
    hit: Hit,
    /// The row that a refused press since then met.
    refused: Option<Hit>,
}

/// Whether a press on this row saves an edit of the World at once, opens a
/// text draft or makes the next click on the map save an edit.
fn edits(control: &Control) -> bool {
    matches!(
        control,
        Control::Delete
            | Control::Undo
            | Control::Redo
            | Control::Nudge(_)
            | Control::Order(_)
            | Control::SubLayer
            | Control::Coordinates
            | Control::Field(_)
            | Control::GradeRoad(_)
            | Control::ZoneName
            | Control::ZoneParent(_)
            | Control::ZoneCreate(_)
            | Control::ZoneDelete
            | Control::AnchorCreate
            | Control::AnchorMove
            | Control::AnchorDelete
            | Control::PortalAnchor { .. }
            | Control::PortalLocation
            | Control::PortalClear
            | Control::PortalPick
            | Control::ObjectLook { .. }
    )
}

/// Whether a press on this row chooses what Place mode puts down. It saves
/// nothing and says what it chose, so only the rest of a quick run is
/// refused: the row of the type chosen before takes its looks with it.
fn chooses(control: &Control) -> bool {
    matches!(
        control,
        Control::PlacePalette(_)
            | Control::StampPalette(_)
            | Control::EraseObjects
            | Control::Look { .. }
            | Control::LookNext
            | Control::ScatterObjects(_)
            | Control::ScatterDensity(_)
            | Control::ScatterDistance(_)
    )
}

impl Application {
    /// Whether two physical pixels are at most `SAME_SPOT` logical ones
    /// apart on each axis.
    pub(super) fn same_spot(&self, a: (u32, u32), b: (u32, u32)) -> bool {
        let (logical, physical) = (self.ui.logical_size(), self.ui.size);
        let near = |a: u32, b: u32, logical: u32, physical: u32| {
            u64::from(a.abs_diff(b)) * u64::from(logical)
                <= u64::from(SAME_SPOT) * u64::from(physical)
        };
        near(a.0, b.0, logical.0, physical.0) && near(a.1, b.1, logical.1, physical.1)
    }

    /// The pointer is at physical pixel `at`, or outside the window. Away
    /// from the last press, the next one means what it meets.
    pub(super) fn pointer_moved(&mut self, at: Option<(u32, u32)>) {
        if let Some(last) = &self.last_press
            && at.is_none_or(|at| !self.same_spot(last.at, at))
        {
            self.last_press = None;
        }
    }

    /// Whether to refuse a press at `at` that meets `hit`: the last press
    /// that was not refused, at the same place, met something else, and this
    /// one would edit. The next press on the same row goes through, but only
    /// once the run of quick presses has ended: `clicks` is this press's
    /// number in its run.
    pub(super) fn refuse_press(&mut self, at: (u32, u32), hit: &Hit, clicks: u8) -> bool {
        self.pointer_moved(Some(at));
        let (counts, guarded) = match hit {
            Hit::World(..) | Hit::Outside => {
                self.last_press = None;
                return false;
            }
            Hit::Control(Control::EditDraft | Control::ApplyDraft | Control::CancelDraft) => {
                (true, false)
            }
            // Any other press on a panel closes or applies an open draft; the
            // palette filter keeps its text and is none.
            _ if self.tools.draft_text().is_some() && !self.tools.filter_focused() => (true, true),
            Hit::Control(control) => (true, edits(control) || (clicks > 1 && chooses(control))),
            // A row without a use now, such as a move at its edge.
            Hit::Panel => (false, false),
        };
        let refused = guarded
            && self.last_press.as_ref().is_some_and(|last| {
                last.hit != *hit && (clicks > 1 || last.refused.as_ref() != Some(hit))
            });
        if refused {
            if let Some(last) = &mut self.last_press {
                last.at = at;
                last.refused = Some(hit.clone());
            }
        } else if counts {
            self.last_press = Some(LastPress {
                at,
                hit: hit.clone(),
                refused: None,
            });
        }
        refused
    }
}
