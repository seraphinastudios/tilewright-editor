// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Small fixtures several test modules share: rewriting a JSON file of a
//! test world, a session's revision and last saved change, and the test
//! application under a person's actor.
use super::acknowledge_ui;
use super::zones::zone_application;
use crate::prototype::Application;
use serde_json::Value;
use std::fs;
use std::path::Path;
use tilewright_editor_commands::History;
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewLimits, loader};
use tilewright_editor_ui::{Actor, Session};

const PERSON: &str = "human:tester";

pub(super) fn edit_json(root: &Path, path: &str, change: impl FnOnce(&mut Value)) {
    let path = root.join(path);
    let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut value);
    fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
}

pub(super) fn revision(session: &Session) -> [u8; 32] {
    session.history().document().revision()
}

/// The sealed transaction of the last change the session saved (the
/// newest Undo step): what a pending change's `sealed()` gave before every
/// edit was saved at once.
pub(super) fn saved(session: &Session) -> &str {
    session
        .history()
        .applied()
        .last()
        .expect("a saved change")
        .forward
}

/// The 1280x800 test application, its session rebuilt with the person's
/// actor as `--actor human:tester` makes it.
pub(super) fn person_application(prepare: impl FnOnce(&Path)) -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = zone_application(prepare);
    let document = WorldDocument::open_prototype(&temporary.path().join("world")).unwrap();
    let (catalog, resources) = loader::load(
        document.source(),
        document.world(),
        PreviewLimits::default(),
    )
    .unwrap();
    app.session = Session::new(
        History::new(document),
        catalog,
        resources,
        Actor::new(PERSON).unwrap(),
    );
    app.rebuild().unwrap();
    acknowledge_ui(&mut app);
    (temporary, app)
}
