// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Hidden render layers (`ViewSpec::hidden_layers`, ADR 0021, E3): a hidden
//! layer emits none of its terrain or objects, so they are neither drawn
//! nor picked, while the cell reference scene and every other layer are
//! unchanged; the default draws every layer, exactly as before. The world
//! is the MIT neutral sample: ground layers `floor` and `edge` (which its
//! transitions draw into) and placed objects on `item`.

use std::collections::BTreeSet;
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{
    PreparedPreview, PreviewCatalog, PreviewLimits, ReadyResources, SelectionKey, ViewSpec, loader,
    prepare,
};
use tilewright_editor_testkit::fixture_world;

fn sample() -> (WorldDocument, PreviewCatalog, ReadyResources) {
    let document = WorldDocument::open(&fixture_world("prototype-neutral")).unwrap();
    let (catalog, resources) = loader::load(
        document.source(),
        document.world(),
        PreviewLimits::default(),
    )
    .unwrap();
    (document, catalog, resources)
}

fn view(document: &WorldDocument, catalog: &PreviewCatalog, hidden: &[&str]) -> ViewSpec {
    let mut view = catalog.default_view(document.world(), 320, 240, 1);
    view.hidden_layers = hidden.iter().map(|name| (*name).to_owned()).collect();
    view
}

fn prepared(hidden: &[&str]) -> PreparedPreview {
    let (document, catalog, resources) = sample();
    prepare(
        document.world(),
        &catalog,
        &resources,
        &view(&document, &catalog, hidden),
        PreviewLimits::default(),
    )
    .unwrap()
}

/// What the World scene's picks are of: object uids, and the grids of
/// terrain cells.
fn picked(prepared: &PreparedPreview) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut objects = BTreeSet::new();
    let mut grids = BTreeSet::new();
    for key in prepared.picks.values() {
        match key {
            SelectionKey::Object { uid } => {
                objects.insert(uid.clone());
            }
            SelectionKey::Cell { grid, .. } => {
                grids.insert(grid.clone());
            }
        }
    }
    (objects, grids)
}

/// Every pick of the World scene's exact mask over the whole viewport.
fn masked(prepared: &PreparedPreview) -> BTreeSet<SelectionKey> {
    let mask = prepared.mask(prepared.frame_revision, false).unwrap();
    let [width, height] = mask.size();
    let mut keys = BTreeSet::new();
    for y in 0..height {
        for x in 0..width {
            if let Some(key) = mask.pick(x, y).unwrap() {
                keys.insert(key);
            }
        }
    }
    keys
}

/// The default draws every layer. That this is exactly the output before
/// hidden layers existed is pinned by the unchanged `render` goldens
/// (`crates/tilewright-editor-app/tests/golden`) and MCP report goldens.
#[test]
fn the_default_hides_nothing_and_an_empty_set_draws_the_same_scene_each_time() {
    let (document, catalog, _) = sample();
    assert!(
        catalog
            .default_view(document.world(), 320, 240, 1)
            .hidden_layers
            .is_empty()
    );
    let all = prepared(&[]);
    let (objects, grids) = picked(&all);
    assert!(!objects.is_empty());
    assert_eq!(grids, BTreeSet::from(["edge".into(), "floor".into()]));
    // An empty set is the default: the same scene, quad for quad, and the
    // same frame, byte for byte.
    let again = prepared(&[]);
    assert_eq!(all.scene.quads(), again.scene.quads());
    assert_eq!(
        all.reference_frame().unwrap(),
        again.reference_frame().unwrap()
    );
}

#[test]
fn a_hidden_object_layer_draws_and_picks_none_of_its_objects() {
    let all = prepared(&[]);
    let hidden = prepared(&["item"]);
    let (objects, grids) = picked(&hidden);
    assert!(objects.is_empty(), "{objects:?}");
    assert_eq!(grids, BTreeSet::from(["edge".into(), "floor".into()]));
    assert!(hidden.scene.quads().len() < all.scene.quads().len());
    // Nothing in the mask is an object, and the terrain is what it was.
    let keys = masked(&hidden);
    assert!(
        keys.iter()
            .all(|key| matches!(key, SelectionKey::Cell { .. }))
    );
    let terrain: BTreeSet<_> = masked(&all)
        .into_iter()
        .filter(|key| matches!(key, SelectionKey::Cell { .. }))
        .collect();
    assert!(terrain.is_subset(&keys));
    assert_ne!(
        all.reference_frame().unwrap(),
        hidden.reference_frame().unwrap()
    );
    // The cell reference scene, which places and paints, is unchanged.
    assert_eq!(all.cell_scene.quads(), hidden.cell_scene.quads());
    assert_eq!(all.cell_picks, hidden.cell_picks);
}

#[test]
fn a_hidden_ground_layer_draws_and_picks_none_of_its_cells() {
    let all = prepared(&[]);
    for (grid, kept) in [("floor", "edge"), ("edge", "floor")] {
        let hidden = prepared(&[grid]);
        let (objects, grids) = picked(&hidden);
        assert_eq!(objects, picked(&all).0, "{grid}");
        assert_eq!(grids, BTreeSet::from([kept.to_owned()]), "{grid}");
        assert!(masked(&hidden).iter().all(|key| match key {
            SelectionKey::Cell { grid: picked, .. } => picked == kept,
            SelectionKey::Object { .. } => true,
        }));
        assert_ne!(
            all.reference_frame().unwrap(),
            hidden.reference_frame().unwrap(),
            "{grid}"
        );
        assert_eq!(all.cell_picks, hidden.cell_picks, "{grid}");
    }
    // Every layer hidden: nothing is drawn or picked, only the clear colour.
    let none = prepared(&["floor", "edge", "item"]);
    assert!(none.picks.is_empty());
    assert!(none.scene.quads().is_empty());
    let frame = none.reference_frame().unwrap();
    assert!(
        frame
            .rgba8
            .chunks(4)
            .all(|pixel| pixel == frame.rgba8[..4].to_vec())
    );
}

#[test]
fn a_hidden_name_must_be_a_render_layer_of_the_profile() {
    let (document, catalog, resources) = sample();
    for hidden in [&["sys"][..], &["item", "Item"][..], &[""][..]] {
        let error = prepare(
            document.world(),
            &catalog,
            &resources,
            &view(&document, &catalog, hidden),
            PreviewLimits::default(),
        )
        .err()
        .expect("refused");
        assert_eq!(
            error.0, "hidden layer is not a render layer of the profile",
            "{hidden:?}"
        );
    }
}
