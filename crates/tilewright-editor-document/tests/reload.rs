// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Revision checks and reloads load the next revision from the document's
//! World (World's `load_next`, and `load_indexed_next` with the document's
//! index). These change the tree on disk and compare them with full loads.

use tilewright_editor_document::{Error, WorldDocument};
use tilewright_editor_testkit::fixture_world;

fn copy_tree(source: &std::path::Path, destination: &std::path::Path) {
    std::fs::create_dir_all(destination).unwrap();
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn revision_checks_and_reloads_from_the_world_find_every_change() {
    // They load from the document's World, which only saves parsing:
    // a change to a chunk, to a file that is not a chunk, or one that
    // breaks the tree is found as a full load finds it.
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("world");
    copy_tree(&fixture_world("prototype-neutral"), &root);
    let full = |document: &WorldDocument| {
        tilewright_source::load_edited_in(
            document.source(),
            &document.load_options(),
            &tilewright_source::Overlay::new(),
        )
    };
    let indexed = WorldDocument::open_prototype(&root).unwrap();
    let plain = WorldDocument::open_prototype_unindexed(&root).unwrap();
    assert_eq!(plain.current_revision().unwrap(), plain.revision());
    let chunk = root.join("planes/main/layers/0/-1_0.jsonc");
    let manifest = root.join("world.jsonc");
    let original = std::fs::read_to_string(&chunk).unwrap();
    for (path, text) in [
        (&chunk, format!("{original}\n")),
        (
            &manifest,
            std::fs::read_to_string(&manifest).unwrap() + "\n",
        ),
    ] {
        std::fs::write(path, text).unwrap();
        let expected = full(&plain).unwrap();
        assert_ne!(expected.source_digest(), plain.revision());
        for document in [&indexed, &plain] {
            assert_eq!(
                document.current_revision().unwrap(),
                expected.source_digest()
            );
        }
        let reloaded = plain.reload().unwrap();
        assert!(reloaded.references().is_none());
        assert_eq!(**reloaded.world(), expected);
        assert_eq!(reloaded.load_options(), plain.load_options());
        let reindexed = indexed.reload().unwrap();
        assert_eq!(**reindexed.world(), expected);
        assert!(reindexed.references().is_some());
    }
    std::fs::write(&chunk, "{").unwrap();
    let Err(expected) = full(&plain) else {
        panic!("a broken chunk loaded");
    };
    let Err(Error::Invalid(found)) = plain.current_revision() else {
        panic!("a broken chunk gave a revision");
    };
    assert_eq!(found, expected);
    let Err(Error::Invalid(found)) = plain.reload() else {
        panic!("a broken chunk reloaded");
    };
    assert_eq!(found, expected);
}

#[test]
fn an_indexed_reload_gives_the_world_and_index_a_full_indexed_load_gives() {
    // The reopen after a commit, undo or redo starts from the document's
    // World and the index loaded with it. Whichever chunks it takes, and
    // whether its base came from a full or an incremental load, the World,
    // the index and any diagnostics are those of one full indexed load.
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("world");
    copy_tree(&fixture_world("prototype-neutral"), &root);
    let full = |document: &WorldDocument| {
        tilewright_source::load_indexed_in(
            document.source(),
            &document.load_options(),
            &tilewright_source::Overlay::new(),
        )
    };
    let mut document = WorldDocument::open_prototype(&root).unwrap();
    // The unchanged tree, where every chunk is taken with its references;
    // then one chunk changes, so the other is taken and its references
    // copied; then that other chunk changes, from a base and index that
    // were themselves loaded incrementally; then a file that is not a
    // chunk changes, so nothing is taken.
    let append = |path: &str| {
        let path = root.join(path);
        let text = std::fs::read_to_string(&path).unwrap() + "\n";
        std::fs::write(path, text).unwrap();
    };
    for change in [
        None,
        Some("planes/main/layers/0/-1_0.jsonc"),
        Some("planes/main/layers/0/0_0.jsonc"),
        Some("world.jsonc"),
    ] {
        if let Some(path) = change {
            append(path);
        }
        let (world, references) = full(&document).unwrap();
        assert!(!references.is_empty());
        let reloaded = document.reload().unwrap();
        assert_eq!(**reloaded.world(), world, "after {change:?}");
        assert_eq!(reloaded.references(), Some(&references), "after {change:?}");
        assert_eq!(reloaded.load_options(), document.load_options());
        assert_eq!(change.is_none(), reloaded.revision() == document.revision());
        document = reloaded;
    }
    std::fs::write(root.join("planes/main/layers/0/0_0.jsonc"), "{").unwrap();
    let Err(expected) = full(&document) else {
        panic!("a broken chunk loaded");
    };
    let Err(Error::Invalid(found)) = document.reload() else {
        panic!("a broken chunk reloaded");
    };
    assert_eq!(found, expected);
}
