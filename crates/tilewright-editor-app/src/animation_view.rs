// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Animation playback in the view (docs/OFFLINE-PROTOTYPE.md#animation,
//! `decisions/0023-animation.md`): the view clock that chooses each catalog
//! animation's frame, and the sidebar's playback rows after the View row,
//! offered while the catalog has an animation that changes frame. The view
//! plays by default (the scripted demonstration starts paused at 0, so its
//! evidence is reproducible); a row pauses and plays, one steps to the next
//! frame change, and one scrubs: a click along it sets the clock. Playback
//! is view state only, never written to the World.
//!
//! While playing, the view is drawn again on a timer: at the earliest frame
//! change of the animations the view draws (the shared renderer says when,
//! `tilewright_editor_preview::next_change`), at most about 60 times a
//! second, and never while paused or when nothing changes, so a still view
//! costs nothing. A redraw compiles the prepared view again at the new clock
//! (`PreparedPreview::retime`): nothing is prepared again, and a stroke, a
//! draft or a pick step goes on.
use super::{Application, Result, UiRows, ViewNote};
use crate::workspace_ui::Control;
use std::time::Instant;

/// What the next redraw was worked out for ([`Playback::due`]).
type DueKey = (u64, u64, u64, u64);

/// The view clock, playing or paused (ADR 0023).
#[derive(Debug)]
pub(super) struct Playback {
    /// Whether the clock runs.
    pub(super) playing: bool,
    /// The clock at `since`, in milliseconds; the clock itself while
    /// paused.
    clock: u64,
    /// When the clock was `clock`, while playing; `None` until the first
    /// tick, so a session that never ticks stays at its clock.
    since: Option<Instant>,
    /// The clock the World scene was last compiled at.
    pub(super) drawn: u64,
    /// When the view next needs drawing again, for the prepared scene and
    /// the clock drawn it was worked out for: `(scene, drawn, placed,
    /// scattered)`,
    /// where `scene` counts the scenes prepared and the last two the
    /// previews of a placement and of a scatter. Asked again only when one of them
    /// changes, so a playing view whose next change is far off costs one
    /// comparison per turn of the loop.
    due: Option<(DueKey, Option<u64>)>,
}

impl Default for Playback {
    /// Playing from 0, the desktop's default.
    fn default() -> Self {
        Self {
            playing: true,
            clock: 0,
            since: None,
            drawn: 0,
            due: None,
        }
    }
}

impl Playback {
    /// Paused at 0: the scripted demonstration's clock.
    pub(super) fn paused() -> Self {
        Self {
            playing: false,
            ..Self::default()
        }
    }
    /// The clock at `at`: while playing, the clock then plus the whole
    /// milliseconds since; while paused, the clock.
    pub(super) fn at(&self, at: Instant) -> u64 {
        match (self.playing, self.since) {
            (true, Some(since)) => {
                let elapsed = at.saturating_duration_since(since).as_millis();
                self.clock
                    .saturating_add(u64::try_from(elapsed).unwrap_or(u64::MAX))
            }
            _ => self.clock,
        }
    }
    /// Stops the clock at `at`, or starts it from there.
    fn toggle(&mut self, at: Instant) {
        self.clock = self.at(at);
        self.playing = !self.playing;
        self.since = self.playing.then_some(at);
    }
    /// Pauses at `clock`.
    fn hold(&mut self, clock: u64) {
        self.playing = false;
        self.clock = clock;
        self.since = None;
    }
}

/// `millis` as seconds with two decimals: `1.25 s`.
pub(super) fn seconds(millis: u64) -> String {
    format!("{}.{:02} s", millis / 1000, millis % 1000 / 10)
}

/// The play row: whether the view plays, and the clock drawn.
pub(super) fn play_row(playing: bool, clock: u64) -> String {
    if playing {
        format!("Animation: playing, {}", seconds(clock))
    } else {
        format!("Animation: paused at {}", seconds(clock))
    }
}

/// The step row.
pub(super) const STEP_ROW: &str = "Step to the next frame";

/// The scrub row: where the clock is within one span of `span`
/// milliseconds, the longest period of the catalog's animations.
pub(super) fn scrub_row(clock: u64, span: u64) -> String {
    format!(
        "Scrub: {} of {} (click along)",
        seconds(clock % span.max(1)),
        seconds(span)
    )
}

/// The status line after a playback row.
pub(super) fn playback_status(playing: bool, clock: u64) -> String {
    if playing {
        format!(
            "Playing from {}. Nothing is written; the Animation row pauses.",
            seconds(clock)
        )
    } else {
        format!(
            "Paused at {}. Nothing is written; the Animation row plays.",
            seconds(clock)
        )
    }
}

/// The status line when a step finds no later frame change.
pub(super) const STEP_NONE: &str =
    "No animation in the view changes frame after this; nothing to step to.";

impl Application {
    /// The playback rows, after the View row, while the catalog has an
    /// animation that changes frame: the same rows wherever the view is,
    /// so panning never moves the rows below.
    pub(super) fn playback_rows(&self, rows: &mut UiRows) {
        let Some(span) = self.session.catalog().longest_period() else {
            return;
        };
        let clock = self.playback.drawn;
        rows.push((
            play_row(self.playback.playing, clock),
            Some(Control::AnimationPlay),
            true,
            self.playback.playing,
        ));
        rows.push((STEP_ROW.into(), Some(Control::AnimationStep), true, false));
        rows.push((
            scrub_row(clock, span),
            Some(Control::AnimationScrub),
            true,
            false,
        ));
    }

    /// A View or playback row's control at `at`: the View row turns the
    /// view (ADR 0022). The scrub row's needs where it was clicked, so its
    /// control alone does nothing ([`Self::scrub_playback`]).
    pub(super) fn playback_control(&mut self, control: &Control, at: Instant) -> Result<()> {
        match control {
            Control::TurnView => self.turn_view(),
            Control::AnimationPlay => self.toggle_playback(at),
            Control::AnimationStep => self.step_playback(at),
            _ => Ok(()),
        }
    }

    /// The play row: pause, or play from the clock shown.
    pub(super) fn toggle_playback(&mut self, at: Instant) -> Result<()> {
        self.playback.toggle(at);
        self.retime(self.playback.at(at))?;
        self.view_note = Some(ViewNote::Playback(playback_status(
            self.playback.playing,
            self.playback.drawn,
        )));
        Ok(())
    }

    /// The step row: pause, and move the clock to the next time any
    /// animation the view draws changes frame.
    pub(super) fn step_playback(&mut self, at: Instant) -> Result<()> {
        let clock = self.playback.at(at);
        let Some(next) = self.next_change(clock) else {
            self.playback.hold(clock);
            self.retime(clock)?;
            self.view_note = Some(ViewNote::Playback(STEP_NONE.into()));
            return Ok(());
        };
        self.playback.hold(next);
        self.retime(next)?;
        self.view_note = Some(ViewNote::Playback(playback_status(false, next)));
        Ok(())
    }

    /// The scrub row, clicked at physical pixel column `x`: pause, and set
    /// the clock to that fraction of the span, the longest period of the
    /// catalog's animations, so every animation shows each of its frames
    /// somewhere along the row.
    pub(super) fn scrub_playback(&mut self, x: u32) -> Result<()> {
        let Some(span) = self.session.catalog().longest_period() else {
            return Ok(());
        };
        let Some(bounds) = self
            .ui
            .widgets
            .iter()
            .find(|widget| widget.control == Some(Control::AnimationScrub))
            .map(|widget| widget.bounds)
        else {
            return Ok(());
        };
        let offset = u64::from(x.saturating_sub(bounds.x).min(bounds.width));
        let clock = span * offset / u64::from(bounds.width.max(1));
        self.playback.hold(clock);
        self.retime(clock)?;
        self.view_note = Some(ViewNote::Playback(playback_status(false, clock)));
        Ok(())
    }

    /// Compiles the World scene again at `clock`, if it is not drawn at it.
    /// A refusal pauses playback where it was.
    fn retime(&mut self, clock: u64) -> Result<()> {
        self.view.clock_millis = clock;
        if let Err(error) = self.prepared.retime(clock) {
            self.playback.hold(self.playback.drawn);
            self.view.clock_millis = self.playback.drawn;
            return Err(format!("The animation stays paused: {error}"));
        }
        self.playback.drawn = clock;
        Ok(())
    }

    /// One turn of the event loop at `at`: while playing, starts the clock
    /// on the first turn, and when the earliest frame change of the view
    /// is due (never sooner than the rate cap after the last), compiles the
    /// view again at the clock. Whether the frame must be presented again.
    /// Nothing happens while paused, blocked, or when no animation in the
    /// view changes again.
    pub(super) fn tick_playback(&mut self, at: Instant) -> bool {
        if !self.playback.playing || self.blocked.is_some() || !self.session.catalog().animates() {
            return false;
        }
        if self.playback.since.is_none() {
            self.playback.since = Some(at);
        }
        // The object a click would put down plays too, so the next change is
        // also another one's when the pointer moves to another tile.
        let placed = self.place_ghost().map_or(0, |ghost| ghost.made);
        let scattered = self.scatter_preview().map_or(0, |preview| preview.made);
        let key = (self.prepared_scenes, self.playback.drawn, placed, scattered);
        let due = match self.playback.due {
            Some((cached, due)) if cached == key => due,
            _ => {
                let due = tilewright_editor_preview::next_redraw(
                    self.next_change(self.playback.drawn),
                    true,
                    self.playback.drawn,
                );
                self.playback.due = Some((key, due));
                due
            }
        };
        let clock = self.playback.at(at);
        match due {
            Some(due) if clock >= due => match self.retime(clock) {
                Ok(()) => true,
                // Paused where it was, and the status line says why.
                Err(reason) => {
                    self.view_note = Some(ViewNote::Playback(reason));
                    true
                }
            },
            _ => false,
        }
    }
}
