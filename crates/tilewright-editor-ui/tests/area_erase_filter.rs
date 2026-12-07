// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The prototype filter an area erase records
//! ([`ToolState::area_erase_filter`]): the palette's own prototypes the
//! palette filter keeps, exactly the rows it shows, sorted and distinct;
//! refused when it keeps none or more than the engine's 64. Every catalog
//! is a temporary copy of the MIT neutral sample with extra prototypes,
//! each a plain copy of `stone`, granted in the order given.
use std::{fs, path::Path};
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewCatalog, PreviewLimits, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::inspector::MAX_CHOICES;
use tilewright_editor_ui::remove_objects::MAXIMUM_FILTER_PROTOS;
use tilewright_editor_ui::tools::{ToolMode, ToolState, object_palette};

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

/// The sample's catalog with `ids` added as prototypes drawn with the
/// stone's art and granted, in this order, after the sample's grants.
fn catalog_with(ids: &[String]) -> PreviewCatalog {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&fixture_world("prototype-neutral"), dir.path());
    for id in ids {
        fs::write(
            dir.path().join(format!("defs/proto/{id}.jsonc")),
            serde_json::to_vec_pretty(&serde_json::json!({
                "format": "tilewright.def/1", "type": "proto", "id": id, "fields": {}
            }))
            .unwrap(),
        )
        .unwrap();
    }
    let path = dir.path().join("preview.jsonc");
    let mut catalog: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for id in ids {
        catalog["prototypes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"proto": id, "resource": "stone", "anchor": "standing"}));
        catalog["editing"]["objects"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"proto": id, "layer": "item"}));
    }
    fs::write(&path, serde_json::to_vec_pretty(&catalog).unwrap()).unwrap();
    let document = WorldDocument::open(dir.path()).unwrap();
    loader::load(
        document.source(),
        document.world(),
        PreviewLimits::default(),
    )
    .unwrap()
    .0
}

/// Place mode with the filter `text` committed.
fn filtered(text: &str) -> ToolState {
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Place);
    tools.focus_filter().unwrap();
    tools.input(text).unwrap();
    tools.release_filter();
    tools
}

#[test]
fn more_than_the_engine_s_limit_refuses_and_the_kept_ones_are_sorted_and_distinct() {
    // 70 grants matching "q0", listed in descending order.
    let ids: Vec<String> = (0..70).rev().map(|n| format!("q0{n:02}")).collect();
    let catalog = catalog_with(&ids);
    const { assert!(70 > MAXIMUM_FILTER_PROTOS) };
    let refused = filtered("q0").area_erase_filter(&catalog).unwrap_err();
    assert!(
        refused.0.starts_with("More than 64 prototypes match"),
        "{refused}"
    );
    // 64 is still recorded, sorted by byte, each once.
    let kept = filtered("q00")
        .area_erase_filter(&catalog)
        .unwrap()
        .unwrap();
    let mut expected: Vec<String> = (0..10).map(|n| format!("q00{n}")).collect();
    expected.sort();
    assert_eq!(kept, expected);
    let kept = filtered("q0")
        .area_erase_filter(&catalog_with(&ids[ids.len() - 64..]))
        .unwrap()
        .unwrap();
    assert_eq!(kept.len(), 64);
    assert!(kept.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(kept.first().map(String::as_str), Some("q000"));
    // No match, and an empty filter.
    assert!(filtered("zzz").area_erase_filter(&catalog).is_err());
    assert_eq!(ToolState::default().area_erase_filter(&catalog), Ok(None));
}

#[test]
fn the_filter_matches_exactly_the_rows_the_capped_palette_shows() {
    // 300 grants g000..g299 besides the sample's six: the palette shows the
    // first 256 in id order.
    let ids: Vec<String> = (0..300).map(|n| format!("g{n:03}")).collect();
    let catalog = catalog_with(&ids);
    let palette = object_palette(&catalog);
    assert_eq!(palette.len(), MAX_CHOICES);
    assert!(catalog.editing().objects.len() > MAX_CHOICES);
    // "g2" matches g200..g299 among the grants (100, over the limit), but
    // the palette shows only those up to its 256th row.
    let shown: Vec<String> = palette
        .iter()
        .filter(|proto| proto.contains("g2"))
        .map(|proto| (*proto).to_owned())
        .collect();
    assert!(!shown.is_empty() && shown.len() < 100);
    let kept = filtered("g2").area_erase_filter(&catalog).unwrap().unwrap();
    assert_eq!(kept, shown);
    assert!(!kept.contains(&"g299".to_owned()));
}
