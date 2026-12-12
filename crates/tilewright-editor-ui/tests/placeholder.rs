// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! An object the catalog maps no art for draws with placeholder art (ADR
//! 0021) and is picked, selected and moved like any other.
use serde_json::Value;
use std::{fs, path::Path};
use tilewright_editor_commands::{History, RecoveryStore};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreparedPreview, PreviewLimits, loader, prepare};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::{Action, SelectionKey, Session};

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

/// The neutral sample whose catalog maps no art for `marker` (and so
/// grants nothing per prototype for it); `marker_1` stays movable by uid.
fn fixture() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    let path = dir.path().join("preview.jsonc");
    let mut catalog: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    catalog["prototypes"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["proto"] != "marker");
    catalog["editing"]["objects"]
        .as_array_mut()
        .unwrap()
        .retain(|grant| grant["proto"] != "marker");
    fs::write(&path, serde_json::to_vec_pretty(&catalog).unwrap()).unwrap();
    let document = WorldDocument::open(dir.path()).unwrap();
    let (catalog, resources) = loader::load(
        document.source(),
        document.world(),
        PreviewLimits::default(),
    )
    .unwrap();
    let session = Session::new(
        History::new(document),
        catalog,
        resources,
        tilewright_editor_ui::Actor::new("editor:prototype").unwrap(),
    );
    (dir, session)
}

fn prepared(session: &Session) -> PreparedPreview {
    let view = session
        .catalog()
        .default_view(session.world(), 640, 480, session.generation());
    prepare(
        session.world(),
        session.catalog(),
        session.resources(),
        &view,
        PreviewLimits::default(),
    )
    .unwrap()
}

/// The pixels of the frame that pick `uid`.
fn picked(prepared: &PreparedPreview, generation: u64, uid: &str) -> Vec<(u32, u32)> {
    let mask = prepared.mask(generation, false).unwrap();
    let [width, height] = mask.size();
    let key = Some(SelectionKey::Object { uid: uid.into() });
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .filter(|&(x, y)| mask.pick(x, y).unwrap() == key)
        .collect()
}

#[derive(Default)]
struct Records(Vec<String>);
impl RecoveryStore for Records {
    fn retain(&mut self, inverse: &str) -> Result<(), String> {
        self.0.push(inverse.into());
        Ok(())
    }
}

#[test]
fn a_placeholder_object_is_picked_selected_and_moved() {
    let (_dir, mut session) = fixture();
    let generation = session.generation();
    let before = prepared(&session);
    assert!(
        before
            .diagnostics
            .iter()
            .any(|d| d.code == "preview.placeholder-art" && d.message.ends_with(": marker."))
    );
    let pixels = picked(&before, generation, "marker_1");
    assert!(pixels.len() > 100, "{}", pixels.len());
    let (x, y) = pixels[pixels.len() / 2];
    let key = before.pick(generation, x, y, false).unwrap().unwrap();
    assert_eq!(
        key,
        SelectionKey::Object {
            uid: "marker_1".into()
        }
    );
    let mut records = Records::default();
    session
        .dispatch(
            Action::Select {
                generation,
                key: key.clone(),
            },
            &mut records,
        )
        .unwrap();
    assert_eq!(session.selection(), Some(&key));
    // Publication is checked, which only Linux provides; World refuses it elsewhere.
    if !cfg!(target_os = "linux") {
        return;
    }
    let expected = session.history().document().revision();
    session
        .dispatch(
            Action::Move {
                uid: "marker_1".into(),
                x: 4,
                y: 2,
                expected,
            },
            &mut records,
        )
        .unwrap();
    assert_eq!(session.world().object("marker_1").unwrap().at, Some([4, 2]));
    // Drawn with the placeholder one tile to the right, still picked.
    let after = prepared(&session);
    let moved = picked(&after, session.generation(), "marker_1");
    assert_eq!(moved.len(), pixels.len());
    assert!(
        moved
            .iter()
            .zip(&pixels)
            .all(|(a, b)| a.0 == b.0 + 32 && a.1 == b.1)
    );
    session.dispatch(Action::Undo, &mut records).unwrap();
    assert_eq!(session.world().object("marker_1").unwrap().at, Some([3, 2]));
}
