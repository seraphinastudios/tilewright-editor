// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! `Session::applied_steps` reads the undo stack with the Action of each
//! step, and the uid a placement assigned.
//! Publishing is checked on Linux only; elsewhere World refuses it.
#![cfg(target_os = "linux")]

use serde_json::{Value, json};
use std::{fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewLimits, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::uid::SeededUidSource;
use tilewright_editor_ui::{Action, Actor, RefusalCode, Session};

fn copy_tree(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}
fn open(root: &Path) -> Session {
    let document = WorldDocument::open(root).unwrap();
    let (catalog, resources) = loader::load(
        document.source(),
        document.world(),
        PreviewLimits::default(),
    )
    .unwrap();
    let mut session = Session::new(
        History::new(document),
        catalog,
        resources,
        Actor::new("agent:steps").unwrap(),
    );
    session.set_uid_source(Box::new(SeededUidSource::new(3)));
    session
}
struct Records;
impl RecoveryStore for Records {
    fn retain(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
}
fn revision(session: &Session) -> [u8; 32] {
    session.history().document().revision()
}
fn label(session: &Session, text: &str) -> Action {
    Action::SetField {
        uid: "marker_1".into(),
        field: "label".into(),
        value: json!(text),
        expected: revision(session),
    }
}
fn place(session: &Session) -> Action {
    Action::Place {
        plane: "main".into(),
        layer: 0,
        x: 2,
        y: 2,
        proto: "marker".into(),
        facing: None,
        look: None,
        expected: revision(session),
    }
}
/// The actions of the applied steps, oldest first.
fn actions(session: &Session) -> Vec<Action> {
    session
        .applied_steps()
        .map(|step| step.origin.unwrap().action().clone())
        .collect()
}
fn run(session: &mut Session, action: Action) {
    session.dispatch(action, &mut Records).unwrap();
}

#[test]
fn applied_steps_follow_edits_undo_redo_and_new_edits() {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    let mut session = open(dir.path());
    assert_eq!(session.applied_steps().len(), 0);
    let first = label(&session, "First");
    let before = revision(&session);
    let sealed = session
        .dry_run(first.clone(), |prepared| {
            prepared.change.sealed().to_owned()
        })
        .unwrap();
    assert_eq!(session.applied_steps().len(), 0, "a dry run adds no step");
    run(&mut session, first.clone());
    let step = session.applied_steps().next().unwrap();
    assert_eq!(step.origin.unwrap().action(), &first);
    assert_eq!(step.origin.unwrap().actor().as_str(), "agent:steps");
    assert_eq!(step.origin.unwrap().placed(), None);
    assert_eq!(
        (step.transaction, step.before, step.after),
        (sealed.as_str(), before, revision(&session))
    );
    // A refused edit, a dry run and an edit that changes nothing add no
    // step.
    let stale = Action::SetField {
        uid: "marker_1".into(),
        field: "label".into(),
        value: json!("Refused"),
        expected: before,
    };
    let refused = session.dispatch(stale, &mut Records).unwrap_err();
    assert_eq!(refused.code(), RefusalCode::RevisionStale);
    let tried = label(&session, "Tried");
    session.dry_run(tried, |_| ()).unwrap();
    let location = session.world().object("marker_1").unwrap().at.unwrap();
    let still = Action::Move {
        uid: "marker_1".into(),
        x: i64::from(location[0]),
        y: i64::from(location[1]),
        expected: revision(&session),
    };
    let none = session.dispatch(still, &mut Records).unwrap_err();
    assert_eq!(none.code(), RefusalCode::ChangeNone);
    assert_eq!(actions(&session), std::slice::from_ref(&first));
    let second = place(&session);
    run(&mut session, second.clone());
    let last = session.applied_steps().last().unwrap();
    let sealed: Value = serde_json::from_str(last.transaction).unwrap();
    let placed = sealed["operations"][0]["object"]["uid"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(last.origin.unwrap().placed(), Some(placed.as_str()));
    assert_eq!(actions(&session), [first.clone(), second.clone()]);
    // A dry run of Undo changes nothing; an undone step leaves; a redone
    // one returns with its Action.
    session.dry_run(Action::Undo, |_| ()).unwrap();
    assert_eq!(
        actions(&session),
        [first.clone(), second.clone()],
        "a dry-run undo changes nothing"
    );
    run(&mut session, Action::Undo);
    assert_eq!(actions(&session), std::slice::from_ref(&first));
    run(&mut session, Action::Redo);
    assert_eq!(actions(&session), [first.clone(), second.clone()]);
    assert_eq!(
        session
            .applied_steps()
            .last()
            .unwrap()
            .origin
            .unwrap()
            .placed(),
        Some(placed.as_str())
    );
    // A new edit after an undo drops the undone step for good.
    run(&mut session, Action::Undo);
    let third = label(&session, "Third");
    run(&mut session, third.clone());
    assert_eq!(actions(&session), [first, third]);
    assert_eq!(session.history().depths(), (2, 0));
}
