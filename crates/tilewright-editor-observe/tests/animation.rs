// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Animation in the read-only commands (ADR 0023): `render --clock`, the
//! `catalog` report's `animation` member and `lint`'s
//! `catalog.animation_*` findings, on a copy of the neutral sample whose
//! grass alternates with sand.
use serde_json::{Value, json};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tilewright_editor_observe::cli::{self, Outcome};
use tilewright_editor_observe::render::{self, Rendered};
use tilewright_editor_preview::{PreviewLimits, ReferenceFrame, loader};
use tilewright_editor_testkit::fixture_world;

fn arguments(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

fn draw(root: &Path, extra: &[&str]) -> Result<Rendered, Outcome> {
    let root = root.to_str().unwrap();
    let mut list = vec!["--json", "--out", "unused.png", root];
    list.extend_from_slice(extra);
    let request = cli::render_request(&arguments(&list))?;
    let observed = render::open(&request)?;
    render::render(&observed, &request)
}

fn report(rendered: Rendered) -> Value {
    let outcome = rendered.finish(1234, &[0xab; 32]);
    assert_eq!(outcome.code, cli::EXIT_SUCCESS);
    serde_json::from_str(&outcome.stdout).unwrap()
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

/// A copy of the neutral sample whose catalog entry for `proto` gets
/// `animation`.
fn animated(proto: &str, animation: &Value) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("world");
    copy_tree(&fixture_world("prototype-neutral"), &root);
    let path = root.join("preview.jsonc");
    let mut catalog: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for entry in catalog["prototypes"].as_array_mut().unwrap() {
        if entry["proto"] == proto {
            entry["animation"] = animation.clone();
        }
    }
    std::fs::write(path, serde_json::to_string_pretty(&catalog).unwrap()).unwrap();
    (directory, root)
}

/// Grass, then sand, 100 ms each, every cell in step.
fn grass_and_sand() -> Value {
    json!({"frames": ["grass", "sand"], "millis": 100, "sync": true})
}

/// The desktop's default view of `root` at `clock`, as the CPU reference
/// renderer draws it.
fn desktop_frame_at(root: &Path, clock: u64) -> ReferenceFrame {
    let document = tilewright_editor_document::WorldDocument::open(root).unwrap();
    let (catalog, resources) = loader::load(
        document.source(),
        document.world(),
        PreviewLimits::default(),
    )
    .unwrap();
    let mut view = catalog.default_view(document.world(), 1280, 800, 1);
    view.clock_millis = clock;
    tilewright_editor_preview::prepare(
        document.world(),
        &catalog,
        &resources,
        &view,
        PreviewLimits::default(),
    )
    .unwrap()
    .reference_frame()
    .unwrap()
}

fn crop(frame: &ReferenceFrame, width: u32, height: u32) -> Vec<u8> {
    let (left, top) = ((frame.width - width) / 2, (frame.height - height) / 2);
    let mut pixels = Vec::new();
    for row in top..top + height {
        let start = ((row * frame.width + left) * 4) as usize;
        pixels.extend_from_slice(&frame.rgba8[start..start + (width * 4) as usize]);
    }
    pixels
}

#[test]
fn render_draws_each_animation_at_the_clock_and_says_so() {
    let (_directory, root) = animated("grass", &grass_and_sand());
    let plain = draw(&root, &[]).unwrap();
    let zero = draw(&root, &["--clock", "0"]).unwrap();
    // Clock 0, the default, is the render as before, report and all.
    assert_eq!(zero.frame, plain.frame);
    let plain_frame = plain.frame.clone();
    let plain = report(plain);
    assert!(plain["image"].get("clock").is_none());
    assert_eq!(report(zero), plain);
    // At 100 ms the grass shows its sand frame, as the desktop does then.
    let later = draw(&root, &["--clock", "100"]).unwrap();
    assert_ne!(later.frame.rgba8, plain_frame.rgba8);
    let (width, height) = (later.frame.width, later.frame.height);
    assert_eq!(
        later.frame.rgba8,
        crop(&desktop_frame_at(&root, 100), width, height)
    );
    assert_eq!(report(later)["image"]["clock"], 100);
    // A loop of 200 ms: 200 is 0 again, though the report says 200.
    let again = draw(&root, &["--clock", "200"]).unwrap();
    assert_eq!(again.frame.rgba8, plain_frame.rgba8);
    // The largest clock JSON holds exactly.
    let largest = draw(&root, &["--clock", "9007199254740991"]).unwrap();
    assert_eq!(report(largest)["image"]["clock"], 9_007_199_254_740_991_u64);
}

#[test]
fn clock_reads_milliseconds_strictly() {
    let world = fixture_world("prototype-neutral");
    let root = world.to_str().unwrap();
    for bad in [
        vec!["--clock"],
        vec!["--clock", "-1"],
        vec!["--clock", "+5"],
        vec!["--clock", "1.5"],
        vec!["--clock", "x"],
        vec!["--clock", ""],
        vec!["--clock", "9007199254740992"],
        vec!["--clock", "1", "--clock", "2"],
    ] {
        let mut list = vec!["--out", "unused.png", root];
        list.extend_from_slice(&bad);
        let outcome = cli::render_request(&arguments(&list)).unwrap_err();
        assert_eq!(outcome.code, cli::EXIT_USAGE, "{bad:?}");
        assert!(
            outcome.stderr.contains("--clock") || outcome.stderr.contains("repeated"),
            "{bad:?}: {}",
            outcome.stderr
        );
    }
    let list = ["--out", "unused.png", root, "--clock", "007"];
    assert_eq!(cli::render_request(&arguments(&list)).unwrap().clock, 7);
}

fn run(command: &str, root: &Path) -> Value {
    let outcome = cli::run(command, &arguments(&["--json", root.to_str().unwrap()]));
    serde_json::from_str(&outcome.stdout).unwrap()
}

#[test]
fn the_catalog_report_sums_up_each_animation() {
    let (_directory, root) = animated(
        "lamp",
        &json!({"frames": [{"resource": "lamp", "millis": 300}, "gate"], "millis": 100,
            "mode": "ping_pong"}),
    );
    let value = run("catalog", &root);
    let entries = value["prototypes"].as_array().unwrap();
    let lamp = entries
        .iter()
        .find(|entry| entry["proto"] == "lamp")
        .unwrap();
    assert_eq!(
        lamp["animation"],
        json!({"mode": "ping_pong", "sync": false, "frames": 2, "period_millis": 400})
    );
    // Only on an entry that sets it.
    let stone = entries
        .iter()
        .find(|entry| entry["proto"] == "stone")
        .unwrap();
    assert!(stone.get("animation").is_none());
}

fn findings(root: &Path, code: &str) -> Vec<Value> {
    run("lint", root)["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["code"] == code)
        .cloned()
        .collect()
}

#[test]
fn lint_names_the_entry_and_frame_of_animation_findings() {
    // Several frames and no duration: only the first ever shows.
    let (_directory, root) = animated("lamp", &json!({"frames": ["lamp", "gate"]}));
    let found = findings(&root, "catalog.animation_still");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["severity"], "warning");
    assert_eq!(
        found[0]["location"],
        json!({"path": "preview.jsonc", "prototype": "lamp", "facing": null, "frame": 1})
    );
    // One frame is a still by design; timed frames move.
    for fine in [
        json!({"frames": ["lamp"]}),
        json!({"frames": ["lamp", "gate"], "millis": 10}),
    ] {
        let (_directory, root) = animated("lamp", &fine);
        assert!(
            findings(&root, "catalog.animation_still").is_empty(),
            "{fine}"
        );
        assert!(
            findings(&root, "catalog.animation_frame_broken").is_empty(),
            "{fine}"
        );
    }
    // A broken frame: the entry, the frame and its resource.
    let (_directory, root) = animated("lamp", &json!({"frames": ["lamp", "gate"], "millis": 10}));
    let path = root.join("preview-assets");
    let gate = std::fs::read_dir(&path)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|file| {
            file.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("gate")
        })
        .unwrap();
    std::fs::write(gate, b"ATX1").unwrap();
    let found = findings(&root, "catalog.animation_frame_broken");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0]["location"],
        json!({"path": "preview.jsonc", "prototype": "lamp", "facing": null, "frame": 1,
            "resource": "gate"})
    );
    assert_eq!(findings(&root, "catalog.broken_art").len(), 1);
}
