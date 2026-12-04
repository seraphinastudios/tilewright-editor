// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Edits refused while the session cannot prepare one say why, in the
//! session's own words ([`tilewright_editor_ui::Session::prepare_refusal`]),
//! not as if an edit were pending: a blocked session, and one whose History
//! needs a reload after an uncertain publication (its change still pending).
use super::shared_string_field::route;
use super::{acknowledge_ui, input_key};
use crate::prototype::Application;
use crate::workspace_ui::Control;
use sdl3::keyboard::Keycode;
use std::fs;
use std::path::{Path, PathBuf};
use tilewright_editor_commands::RecoveryStore;
use tilewright_editor_preview::SelectionKey;
use tilewright_editor_ui::{Action, PENDING_EDIT, PrepareRefusal, SessionPhase};

/// The words dispatch refuses every edit with in a blocked session.
pub(super) const BLOCKED: &str = "session blocked: inspect recovery and reopen explicitly";

/// Retains nothing; a source edit made before retention would refuse the
/// publication instead.
struct Records;
impl RecoveryStore for Records {
    fn retain(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

/// A writer that changes `chunk` once recovery is retained, so the
/// publication's outcome is uncertain and History needs a reload.
struct ConcurrentEdit {
    chunk: PathBuf,
}
impl RecoveryStore for ConcurrentEdit {
    fn retain(&mut self, _: &str) -> Result<(), String> {
        let bytes = fs::read_to_string(&self.chunk).unwrap();
        fs::write(&self.chunk, format!("// concurrent writer\n{bytes}")).unwrap();
        Ok(())
    }
}

/// The sample with `marker_1` selected and its coordinates draft open,
/// holding `4,4`.
fn drafted() -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = super::application();
    app.control(Control::Select).unwrap();
    app.action(Action::Select {
        generation: app.view.frame_revision,
        key: marker(),
    })
    .unwrap();
    app.control(Control::Coordinates).unwrap();
    app.tools.select_all().unwrap();
    app.tools.input("4,4").unwrap();
    acknowledge_ui(&mut app);
    (temporary, app)
}

fn marker() -> SelectionKey {
    SelectionKey::Object {
        uid: "marker_1".into(),
    }
}

/// Block the session as a failed Reopen inspection does: the catalog
/// changed on disk. It is then put back, so only the session's own state
/// refuses an edit. Nothing is pending and History needs no reload.
pub(super) fn block(world: &Path, app: &mut Application) {
    let catalog = world.join("preview.jsonc");
    let original = fs::read(&catalog).unwrap();
    fs::write(&catalog, [original.as_slice(), b"\n"].concat()).unwrap();
    assert!(app.session.dispatch(Action::Reopen, &mut Records).is_err());
    fs::write(&catalog, original).unwrap();
    assert_eq!(app.session.status().phase, SessionPhase::Blocked);
    assert!(!app.session.history().needs_reload());
    assert!(app.session.history().pending().is_none());
}

/// Prepare a move of `marker_2` and accept it while another writer changes
/// the source: History needs a reload and the change stays pending.
pub(super) fn need_reload(world: &Path, app: &mut Application) {
    let expected = app.session.history().document().revision();
    app.session
        .dispatch(
            Action::Move {
                uid: "marker_2".into(),
                x: 2,
                y: 5,
                expected,
            },
            &mut Records,
        )
        .unwrap();
    let mut writer = ConcurrentEdit {
        chunk: world.join("planes/main/layers/0/0_0.jsonc"),
    };
    assert!(app.session.dispatch(Action::Accept, &mut writer).is_err());
    assert!(app.session.history().needs_reload());
    assert!(app.session.history().pending().is_some());
}

/// The open draft's Review and Enter, and a tool edit (Delete), each
/// refused with `reason`; the draft keeps its text and nothing changes.
fn refused_with(app: &mut Application, reason: &str, label: &str) {
    acknowledge_ui(app);
    let pending = app
        .session
        .history()
        .pending()
        .map(|p| p.inverse().to_owned());
    let review = app.control(Control::ApplyDraft).unwrap_err();
    assert_eq!(review, reason, "{label}: Review");
    assert_eq!(app.tools.draft_text(), Some("4,4"), "{label}: kept");
    acknowledge_ui(app);
    let mut input = crate::native_input::NativeInput::new(7);
    let mut clipboard = String::new();
    let enter = route(
        app,
        &mut input,
        &input_key(7, Keycode::Return, false),
        &mut clipboard,
    );
    assert_eq!(enter, Err(reason.to_owned()), "{label}: Enter");
    assert_eq!(app.tools.draft_text(), Some("4,4"), "{label}: kept");
    assert!(app.tools.shared_draft().is_some(), "{label}");
    let delete = app.control(Control::Delete).unwrap_err();
    assert_eq!(delete, reason, "{label}: Delete");
    assert_eq!(app.session.selection(), Some(&marker()), "{label}");
    assert_eq!(
        app.session
            .history()
            .pending()
            .map(|p| p.inverse().to_owned()),
        pending,
        "{label}"
    );
}

/// A blocked session with nothing pending says it is blocked.
#[test]
fn a_blocked_session_says_it_is_blocked() {
    let (temporary, mut app) = drafted();
    block(&temporary.path().join("world"), &mut app);
    assert_eq!(app.session.prepare_refusal(), Some(PrepareRefusal::Blocked));
    refused_with(&mut app, BLOCKED, "blocked");
}

/// A session whose History needs a reload says it is blocked, though its
/// change is still pending: Accept and Cancel are refused too.
#[test]
fn a_session_needing_a_reload_says_it_is_blocked() {
    let (temporary, mut app) = drafted();
    need_reload(&temporary.path().join("world"), &mut app);
    assert_eq!(app.session.prepare_refusal(), Some(PrepareRefusal::Blocked));
    refused_with(&mut app, BLOCKED, "needs reload");
}

/// A pending change keeps today's words.
#[test]
fn a_pending_change_keeps_its_words() {
    let (_temporary, mut app) = drafted();
    let expected = app.session.history().document().revision();
    app.session
        .dispatch(
            Action::Move {
                uid: "marker_2".into(),
                x: 2,
                y: 5,
                expected,
            },
            &mut Records,
        )
        .unwrap();
    assert_eq!(app.session.prepare_refusal(), Some(PrepareRefusal::Pending));
    refused_with(&mut app, PENDING_EDIT, "pending");
}

/// A stroke released after the session became blocked mid-drag (or its
/// History came to need a reload) prepares nothing, says why, and ends.
#[test]
fn a_stroke_released_in_a_blocked_session_says_why_and_ends() {
    use super::sculpt_mode::{drag, heights, release, sculpt_application};
    for reload in [false, true] {
        let (temporary, mut app) = sculpt_application(|root| heights(root, -64, 64, |_, _| 0));
        drag(&mut app, [1, 1], &[]);
        assert!(app.tools.stroke().is_some());
        let world = temporary.path().join("world");
        if reload {
            need_reload(&world, &mut app);
        } else {
            block(&world, &mut app);
        }
        assert_eq!(release(&mut app, [1, 1]).unwrap_err(), BLOCKED, "{reload}");
        assert!(app.tools.stroke().is_none(), "{reload}: the stroke ends");
    }
}

/// The arrow-key nudge in a blocked session says it is blocked; a pause
/// still speaks first.
#[test]
fn the_nudge_says_why_and_a_pause_speaks_first() {
    for reload in [false, true] {
        let (temporary, mut app) = super::application();
        app.action(Action::Select {
            generation: app.view.frame_revision,
            key: marker(),
        })
        .unwrap();
        let world = temporary.path().join("world");
        if reload {
            need_reload(&world, &mut app);
        } else {
            block(&world, &mut app);
        }
        assert_eq!(app.nudge([1, 0]).unwrap_err(), BLOCKED, "{reload}");
        app.blocked = Some(crate::prototype::Blocked::new(
            crate::prototype::BlockCause::Present,
            "test",
        ));
        assert_eq!(
            app.nudge([1, 0]).unwrap_err(),
            "rendering blocked editing: test",
            "{reload}"
        );
    }
}

/// Opening a text draft in a blocked session says it is blocked, and
/// opens none.
#[test]
fn opening_a_draft_in_a_blocked_session_says_why() {
    for reload in [false, true] {
        let (temporary, mut app) = super::application();
        app.control(Control::Select).unwrap();
        app.action(Action::Select {
            generation: app.view.frame_revision,
            key: marker(),
        })
        .unwrap();
        let world = temporary.path().join("world");
        if reload {
            need_reload(&world, &mut app);
        } else {
            block(&world, &mut app);
        }
        acknowledge_ui(&mut app);
        assert_eq!(
            app.control(Control::Coordinates).unwrap_err(),
            BLOCKED,
            "{reload}"
        );
        assert!(app.tools.draft_text().is_none(), "{reload}");
    }
}

/// A click placing the chosen prototype in a blocked session says it is
/// blocked and places nothing.
#[test]
fn placing_in_a_blocked_session_says_why() {
    use super::stamps::{click, stamp_application};
    let (temporary, mut app) = stamp_application();
    block(&temporary.path().join("world"), &mut app);
    assert_eq!(click(&mut app, [4, 1]).unwrap_err(), BLOCKED);
    assert!(app.session.history().pending().is_none());
}

/// A press starting Copy area's rectangle in a blocked session copies
/// nothing, in Copy area's own words for a blocked session.
#[test]
fn a_copy_area_press_in_a_blocked_session_says_why() {
    use super::stamps::{press, stamp_application};
    use super::zones::{button, route};
    let (temporary, mut app) = stamp_application();
    press(&mut app, Keycode::C).unwrap();
    assert!(app.tools.capture_gesture().is_some());
    block(&temporary.path().join("world"), &mut app);
    acknowledge_ui(&mut app);
    let start = super::cell_pixel(&mut app, 0, 2);
    assert_eq!(
        route(&mut app, &button(true, start)).unwrap_err(),
        crate::prototype::capture_view::CAPTURE_BLOCKED
    );
    assert!(app.tools.copy_choice().is_none());
}
