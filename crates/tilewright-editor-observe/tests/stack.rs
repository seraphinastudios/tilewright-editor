// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! `stack`: what is drawn at one pixel of `render`'s image, its bounds,
//! its arguments and its refusals. The query itself is tested against the
//! reference renderer in the preview crate.
use serde_json::{Value, json};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tilewright_editor_observe::cli::{self, Outcome};
use tilewright_editor_observe::render;
use tilewright_editor_preview::mark;
use tilewright_editor_testkit::fixture_world;

fn run(root: &Path, extra: &[&str]) -> Outcome {
    let mut arguments: Vec<OsString> = vec!["--json".into(), root.into()];
    arguments.extend(extra.iter().map(OsString::from));
    cli::run("stack", &arguments)
}

fn stack(root: &Path, extra: &[&str]) -> Value {
    let outcome = run(root, extra);
    assert_eq!(outcome.code, cli::EXIT_SUCCESS, "{extra:?}: {outcome:?}");
    assert!(outcome.stderr.is_empty());
    let value: Value = serde_json::from_str(&outcome.stdout).unwrap();
    assert_eq!(value["format"], "tilewright.editor-stack/1");
    value
}

fn refusal(root: &Path, extra: &[&str]) -> String {
    let outcome = run(root, extra);
    assert_eq!(outcome.code, cli::EXIT_REFUSED, "{extra:?}: {outcome:?}");
    let value: Value = serde_json::from_str(&outcome.stdout).unwrap();
    assert_eq!(value["format"], "tilewright.editor-refusal/1");
    value["code"].as_str().unwrap().to_owned()
}

/// Each entry in short: an object's uid, or `ground x,y`.
fn names(report: &Value) -> Vec<String> {
    report["stack"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            if entry["kind"] == "object" {
                entry["uid"].as_str().unwrap().to_owned()
            } else {
                assert_eq!(entry["kind"], "ground");
                format!("ground {},{}", entry["tile"][0], entry["tile"][1])
            }
        })
        .collect()
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn change(path: &Path, change: impl FnOnce(&mut Value)) {
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    change(&mut value);
    std::fs::write(path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
}

/// The neutral sample with `count` more markers on marker 1's tile, 3, 2:
/// `pile_0` lowest, each one sub-layer above the last until sub-layers run
/// out, then by height.
fn pile(count: usize) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("world");
    copy_tree(&fixture_world("prototype-neutral"), &root);
    change(&root.join("planes/main/layers/0/0_0.jsonc"), |chunk| {
        let objects = chunk["objects"].as_array_mut().unwrap();
        let marker = objects
            .iter()
            .find(|object| object["uid"] == "marker_1")
            .unwrap()
            .clone();
        for index in 0..count {
            let mut object = marker.clone();
            object["uid"] = json!(format!("pile_{index:03}"));
            object["sub_layer"] = json!(index + 1);
            objects.push(object);
        }
    });
    (directory, root)
}

/// The middle of tile 3, 2 in the whole view at scale 1.
const MARKER: [&str; 3] = ["--pixel", "112", "80"];

#[test]
fn entries_run_front_to_back_with_what_decides_their_order() {
    let (_directory, root) = pile(2);
    let report = stack(&root, &MARKER);
    assert_eq!(
        names(&report),
        ["pile_001", "pile_000", "marker_1", "ground 3,2"]
    );
    assert_eq!(report["stack_more"], 0);
    assert_eq!(report["pixel"], json!([112, 80]));
    let front = &report["stack"][0];
    assert_eq!(front["proto"], "marker");
    assert_eq!(front["tile"], json!([3, 2]));
    assert_eq!(front["render_layer"], "item");
    assert_eq!(front["sub_layer"], 2);
    let ground = &report["stack"][3];
    assert!(ground["grid"].is_string() && ground["value"].is_string());
    // The text form holds the same entries.
    let text = cli::run(
        "stack",
        &[
            root.into_os_string(),
            "--pixel".into(),
            "112".into(),
            "80".into(),
        ],
    );
    assert_eq!(text.code, 0);
    assert!(text.stdout.contains("pile_001"), "{}", text.stdout);
}

#[test]
fn the_pixel_is_one_of_the_image_render_draws_with_the_same_options() {
    let (_directory, root) = pile(1);
    let whole = stack(&root, &MARKER);
    // The same place in a region at scale 2: tile 3, 2 is its tile 1, 1.
    let part = stack(
        &root,
        &[
            "--region", "2", "1", "3", "2", "--scale", "2", "--pixel", "96", "96",
        ],
    );
    assert_eq!(part["stack"], whole["stack"]);
    assert_eq!(part["image"]["region"], json!([2, 1, 3, 2]));
    // Its image facts are the render report's.
    let request = cli::render_request(
        &[
            "--json",
            "--out",
            "unused.png",
            "--region",
            "2",
            "1",
            "3",
            "2",
            "--scale",
            "2",
        ]
        .iter()
        .map(OsString::from)
        .chain([root.clone().into_os_string()])
        .collect::<Vec<_>>(),
    )
    .unwrap();
    let observed = render::open(&request).unwrap();
    let rendered = render::render(&observed, &request)
        .unwrap()
        .finish(1, &[0; 32]);
    let rendered: Value = serde_json::from_str(&rendered.stdout).unwrap();
    for (name, value) in part["image"].as_object().unwrap() {
        assert_eq!(rendered["image"][name], *value, "{name}");
    }
    // A hidden layer's objects are not there; the rest still is.
    let hidden = stack(&root, &[&MARKER[..], &["--hide-layers", "item"]].concat());
    assert_eq!(names(&hidden), ["ground 3,2"]);
    assert_eq!(hidden["image"]["hidden_layers"], json!(["item"]));
    let later = stack(&root, &[&MARKER[..], &["--clock", "1500"]].concat());
    assert_eq!(later["image"]["clock"], 1500);
}

#[test]
fn a_turned_view_is_asked_in_its_own_pixels() {
    let (_directory, root) = pile(1);
    change(&root.join("profile/profile.jsonc"), |profile| {
        profile["projection"] = json!({"kind": "isometric", "tile_width": 64, "tile_height": 32});
    });
    // Each turn moves the pile, and finds it whole wherever it went.
    let mut found = Vec::new();
    for rotation in ["0", "90", "180", "270"] {
        let view = |x: u32, y: u32| {
            stack(
                &root,
                &[
                    "--rotation",
                    rotation,
                    "--pixel",
                    &x.to_string(),
                    &y.to_string(),
                ],
            )
        };
        let size = view(0, 0)["image"].clone();
        let [width, height] =
            ["width", "height"].map(|side| u32::try_from(size[side].as_u64().unwrap()).unwrap());
        let at = (0..height)
            .step_by(16)
            .flat_map(|y| (0..width).step_by(16).map(move |x| (x, y)))
            .find(|(x, y)| {
                names(&view(*x, *y)).starts_with(&["pile_000".into(), "marker_1".into()])
            })
            .unwrap_or_else(|| panic!("no pile at {rotation}"));
        found.push(at);
    }
    found.dedup();
    assert_eq!(found.len(), 4, "{found:?}");
}

#[test]
fn a_deep_pile_is_capped_and_counted() {
    let (_directory, root) = pile(100);
    let report = stack(&root, &MARKER);
    assert_eq!(report["stack"].as_array().unwrap().len(), 64);
    // The pile, the marker and the ground, less the 64 listed.
    assert_eq!(report["stack_more"], 100 + 2 - 64);
    assert_eq!(names(&report)[0], "pile_099");
    assert_eq!(names(&report)[63], "pile_036");
}

#[test]
fn a_pixel_outside_the_view_is_refused() {
    let root = fixture_world("prototype-neutral");
    let image = stack(&root, &["--pixel", "0", "0"])["image"].clone();
    let [width, height] = ["width", "height"].map(|side| image[side].as_u64().unwrap());
    let last = [(width - 1).to_string(), (height - 1).to_string()];
    stack(&root, &["--pixel", &last[0], &last[1]]);
    for [x, y] in [
        [width.to_string(), "0".into()],
        ["0".into(), height.to_string()],
        [u32::MAX.to_string(), u32::MAX.to_string()],
    ] {
        assert_eq!(refusal(&root, &["--pixel", &x, &y]), "target.unknown");
    }
    // What `render` refuses, `stack` refuses the same.
    assert_eq!(
        refusal(
            &root,
            &["--pixel", "0", "0", "--region", "-1000", "0", "1", "1"]
        ),
        "target.unknown"
    );
    assert_eq!(
        refusal(&root, &["--pixel", "0", "0", "--hide-layers", "nothing"]),
        "target.unknown"
    );
    assert_eq!(
        refusal(&fixture_world("meadow"), &["--pixel", "0", "0"]),
        "catalog.absent"
    );
}

#[test]
fn the_project_art_mark_is_not_part_of_the_view() {
    let (_directory, root) = pile(0);
    change(&root.join("preview.jsonc"), |catalog| {
        catalog["format"] = json!("tilewright.editor-preview/2");
        catalog["resources"][0]["license"] = json!("project");
    });
    let report = stack(&root, &["--pixel", "0", "0"]);
    let image = &report["image"];
    let height = u32::try_from(image["height"].as_u64().unwrap()).unwrap();
    let rows = u32::try_from(image["mark_rows"].as_u64().unwrap()).unwrap();
    assert_eq!(
        rows,
        mark::rows(u32::try_from(image["width"].as_u64().unwrap()).unwrap())
    );
    stack(&root, &["--pixel", "0", &(height - rows - 1).to_string()]);
    assert_eq!(
        refusal(&root, &["--pixel", "0", &(height - rows).to_string()]),
        "target.unknown"
    );
}

#[test]
fn stack_arguments_are_checked() {
    let root = fixture_world("prototype-neutral");
    for extra in [
        &[][..],
        &["--pixel", "1"],
        &["--pixel", "-1", "0"],
        &["--pixel", "+1", "0"],
        &["--pixel", "1.5", "0"],
        &["--pixel", "4294967296", "0"],
        &["--pixel", "", "0"],
        &["--pixel", "1", "1", "--pixel", "1", "1"],
        &["--pixel", "1", "1", "--json"],
        &["--pixel", "1", "1", "--out", "image.png"],
        &["--pixel", "1", "1", "--scale", "9"],
        &["--pixel", "1", "1", "--region", "0", "0", "0", "1"],
        &["--pixel", "1", "1", "--rotation", "45"],
        &["--pixel", "1", "1", "--clock", "-1"],
        &["--pixel", "1", "1", "--hide-layers", "item,item"],
        &["--pixel", "1", "1", "another"],
    ] {
        let outcome = run(&root, extra);
        assert_eq!(outcome.code, cli::EXIT_USAGE, "{extra:?}: {outcome:?}");
        assert!(outcome.stdout.is_empty(), "{extra:?}");
    }
}
