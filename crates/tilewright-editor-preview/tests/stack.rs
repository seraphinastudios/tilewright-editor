// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Everything drawn under one pixel (ADR 0024): `stack`'s first entry is
//! always the pick, its entries are exactly the selections whose own art
//! covers the pixel, front to back in the scene's draw order, and
//! `silhouette` is where one selection's art is. Each is checked against
//! the reference renderer's masks, top-down and isometric, in turned views,
//! with hidden layers and at animation clocks, over tall art, art with
//! holes, a multi-tile footprint and placeholder art. A benchmark, ignored
//! by default, times the query beside a mask.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fmt::Write, fs, path::Path, time::Instant};
use tilewright_editor_preview::{
    PixelStack, PreparedPreview, PreviewCatalog, PreviewLimits, ReadyResources, SelectionKey,
    ViewSpec, loader, prepare,
};
use tilewright_scene::{SceneBundle, SceneLimits, SemanticId};
use tilewright_source::{SourceRoot, World};

fn put(root: &Path, path: &str, bytes: &[u8]) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// An ATX1 image: `color` where `solid(x, y)`, else fully transparent.
fn atx(width: u32, height: u32, color: [u8; 4], solid: impl Fn(u32, u32) -> bool) -> Vec<u8> {
    let mut bytes = b"ATX1".to_vec();
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    for y in 0..height {
        for x in 0..width {
            bytes.extend(if solid(x, y) { color } else { [0; 4] });
        }
    }
    bytes
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut text, byte| {
            write!(text, "{byte:02x}").unwrap();
            text
        })
}

struct Loaded {
    _directory: tempfile::TempDir,
    world: World,
    catalog: PreviewCatalog,
    resources: ReadyResources,
}

/// A 6 × 6 view of ground layer `floor` and render layers `item` and
/// `roof`. `ring` has a hole, `tower` is tall enough to reach over the tiles
/// behind it, `house` covers 2 × 2 tiles, `blink` shows a wide and a narrow
/// frame in turn, `shadow` is black beside clear black, and `unlisted` is not in the catalog, so it draws as
/// placeholder art.
fn load(isometric: bool, objects: &[Value], size: [i64; 2]) -> Loaded {
    load_on(isometric, objects, size, &json!({"fill": 0}))
}

/// [`load`] on ground of the stored `height`.
fn load_on(isometric: bool, objects: &[Value], size: [i64; 2], height: &Value) -> Loaded {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let text = |path: &str, value: &Value| put(root, path, value.to_string().as_bytes());
    let projection = if isometric {
        json!({"kind": "isometric", "tile_width": 32, "tile_height": 16})
    } else {
        json!({"kind": "top_down", "tile_size": 32})
    };
    text(
        "world.jsonc",
        &json!({"format": "tilewright.world/1", "profile": "profile/profile.jsonc",
            "planes": ["main"]}),
    );
    text(
        "profile/profile.jsonc",
        &json!({"format": "tilewright.profile/1", "id": "stack.test", "version": "1",
            "projection": projection, "render_layers": ["floor", "item", "roof"],
            "ground_layers": ["floor"],
            "definition_types": {"proto": {"schema": "schema/empty.jsonc"}},
            "object_fields": "schema/empty.jsonc", "zone_properties": "schema/empty.jsonc"}),
    );
    text(
        "profile/schema/empty.jsonc",
        &json!({"format": "tilewright.schema/1", "fields": {}}),
    );
    text(
        "planes/main/plane.jsonc",
        &json!({"format": "tilewright.plane/1", "id": "main", "kind": "shared",
            "chunk_size": 32}),
    );
    text(
        "planes/main/layers/0/0_0.jsonc",
        &json!({"format": "tilewright.chunk/1", "plane": "main", "layer": 0, "chunk": [0, 0],
            "terrain": {"floor": {"palette": {"g": "grass"}, "fill": "g"},
                "height": height},
            "objects": objects}),
    );
    let ground = if isometric { (32, 16) } else { (32, 32) };
    let mut resources = Vec::new();
    for (id, (width, height), color, solid) in [
        (
            "grass",
            ground,
            [20, 180, 40, 255],
            (|_, _| true) as fn(u32, u32) -> bool,
        ),
        ("ring", (32, 32), [220, 30, 40, 255], |x, y| {
            !(8..24).contains(&x) || !(8..24).contains(&y)
        }),
        ("tower", (16, 96), [30, 40, 220, 128], |_, _| true),
        ("house", (64, 64), [230, 180, 20, 255], |x, y| x + y >= 32),
        ("wide", (32, 32), [200, 220, 240, 255], |_, _| true),
        ("narrow", (32, 32), [200, 20, 240, 255], |x, _| x < 8),
        ("shadow", (32, 32), [0, 0, 0, 255], |x, _| x < 8),
    ] {
        let bytes = atx(width, height, color, solid);
        let path = format!("preview-assets/{id}.atx1");
        put(root, &path, &bytes);
        resources.push(json!({"id": id, "path": path, "sha256": digest(&bytes),
            "width": width, "height": height, "license": "MIT",
            "author": "Seraphina Studios", "notice": "authored deterministic geometric fixture"}));
    }
    let prototypes = json!([
        {"proto": "grass", "resource": "grass", "anchor": "ground"},
        {"proto": "ring", "resource": "ring", "anchor": "standing"},
        {"proto": "tower", "resource": "tower", "anchor": "standing"},
        {"proto": "shadow", "resource": "shadow", "anchor": "standing"},
        {"proto": "house", "resource": "house", "anchor": "standing", "footprint": [2, 2]},
        {"proto": "blink", "resource": "wide", "anchor": "standing",
            "animation": {"frames": ["wide", "narrow"], "millis": 100, "sync": true}},
    ]);
    for id in [
        "grass", "ring", "tower", "shadow", "house", "blink", "unlisted",
    ] {
        text(
            &format!("defs/proto/{id}.jsonc"),
            &json!({"format": "tilewright.def/1", "type": "proto", "id": id, "fields": {}}),
        );
    }
    text(
        "preview.jsonc",
        &json!({"format": "tilewright.editor-preview/2",
            "profile": {"id": "stack.test", "version": "1"},
            "view": {"plane": "main", "layer": 0, "bounds": [0, 0, size[0], size[1]]},
            "presentation": "schematic", "resources": resources, "prototypes": prototypes,
            "editing": {"movable_uids": [], "terrain": [], "fields": []}}),
    );
    let world = tilewright_source::load(root).unwrap();
    let (catalog, resources) =
        loader::load(&SourceRoot::new(root), &world, PreviewLimits::default()).unwrap();
    Loaded {
        _directory: directory,
        world,
        catalog,
        resources,
    }
}

fn placed(uid: &str, proto: &str, at: [i64; 2], layer: &str, sub_layer: i64) -> Value {
    json!({"uid": uid, "at": at, "proto": proto, "layer": layer, "sub_layer": sub_layer, "z": 0})
}

/// Every kind of art, overlapping.
fn scene_objects() -> Vec<Value> {
    vec![
        placed("ring_a", "ring", [3, 3], "item", 0),
        placed("ring_b", "ring", [3, 3], "item", 0),
        placed("ring_c", "ring", [3, 3], "item", 1),
        placed("blink_1", "blink", [2, 3], "item", 0),
        placed("tower_1", "tower", [3, 5], "item", 0),
        placed("tower_2", "tower", [4, 4], "roof", 0),
        placed("house_1", "house", [1, 1], "item", 0),
        placed("missing_1", "unlisted", [2, 2], "item", 0),
    ]
}

impl Loaded {
    fn view(&self) -> ViewSpec {
        self.catalog.default_view(&self.world, 224, 208, 1)
    }
    fn prepared(&self, view: &ViewSpec) -> PreparedPreview {
        prepare(
            &self.world,
            &self.catalog,
            &self.resources,
            view,
            PreviewLimits::default(),
        )
        .unwrap()
    }
}

fn object(uid: &str) -> SelectionKey {
    SelectionKey::Object { uid: uid.into() }
}

fn uids(stack: &PixelStack) -> Vec<&str> {
    stack
        .keys
        .iter()
        .map(|key| match key {
            SelectionKey::Object { uid } => uid.as_str(),
            SelectionKey::Cell { .. } => "ground",
        })
        .collect()
}

/// Checks `prepared` against the reference renderer: the pick at every
/// pixel, and on a grid of pixels the whole stack, against a mask of each
/// selection drawn on its own. Returns the deepest stack met.
fn check(mut prepared: PreparedPreview, what: &str) -> usize {
    let revision = prepared.frame_revision;
    let mask = prepared.mask(revision, false).unwrap();
    let [width, height] = mask.size();
    let mut stacks = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let stack = prepared.stack(revision, x, y, 64).unwrap();
            assert_eq!(
                stack.keys.first(),
                mask.pick(x, y).unwrap().as_ref(),
                "{what} at {x}, {y}"
            );
            assert_eq!(stack.more(), 0);
            if x % 3 == 0 && y % 3 == 0 {
                stacks.push((x, y, stack));
            }
        }
    }
    // Each selection alone, frontmost part first: the scene's own order.
    let mut fronts: Vec<SemanticId> = Vec::new();
    for quad in prepared.scene.quads().iter().rev() {
        assert!(quad.pickable, "{what}: every World quad is pickable");
        if !fronts.contains(&quad.semantic_id) {
            fronts.push(quad.semantic_id);
        }
    }
    let whole = prepared.scene.clone();
    let mut expected: Vec<Vec<SelectionKey>> = vec![Vec::new(); stacks.len()];
    for id in fronts {
        let key = prepared.picks[&id].clone();
        prepared.scene = whole.clone();
        let quads = prepared.quads_of(&key);
        let silhouette = prepared.silhouette(&quads).unwrap();
        prepared.scene = SceneBundle::from_quads(
            whole.revision(),
            whole.clock_millis(),
            whole.viewport(),
            [0.0; 4],
            quads,
            SceneLimits::default(),
        )
        .unwrap();
        let alone = prepared.mask(revision, false).unwrap();
        for (index, (x, y, _)) in stacks.iter().enumerate() {
            let drawn = alone.pick(*x, *y).unwrap().is_some();
            if drawn {
                expected[index].push(key.clone());
            }
            let outlined = silhouette.as_ref().is_some_and(|s| {
                let (Some(column), Some(row)) = (x.checked_sub(s.left), y.checked_sub(s.top))
                else {
                    return false;
                };
                column < s.width && row < s.height && s.covered[(row * s.width + column) as usize]
            });
            assert_eq!(outlined, drawn, "{what}: {key:?} at {x}, {y}");
        }
    }
    let mut deepest = 0;
    for ((x, y, stack), expected) in stacks.iter().zip(expected) {
        assert_eq!(stack.keys, expected, "{what} at {x}, {y}");
        assert_eq!(stack.total, expected.len());
        deepest = deepest.max(stack.total);
    }
    deepest
}

#[test]
fn the_stack_is_every_selection_drawn_at_a_pixel_and_its_first_is_the_pick() {
    for isometric in [false, true] {
        let loaded = load(isometric, &scene_objects(), [6, 6]);
        for rotation in 0..if isometric { 4 } else { 1 } {
            for clock in [0, 100] {
                let mut view = loaded.view();
                view.rotation = rotation;
                view.clock_millis = clock;
                let what = format!("isometric {isometric}, turn {rotation}, clock {clock}");
                let deepest = check(loaded.prepared(&view), &what);
                assert!(deepest >= 4, "{what}: {deepest}");
            }
        }
    }
}

#[test]
fn a_zoomed_view_off_the_pixel_grid_agrees_too() {
    let loaded = load(true, &scene_objects(), [6, 6]);
    let mut view = loaded.view();
    view.camera.zoom = 3.0;
    view.camera.center = [3.37, 2.81];
    check(loaded.prepared(&view), "zoomed");
}

/// Ground whose corner heights differ, so its tiles are drawn as meshes of
/// slanted quads, whose two triangles meet on a diagonal inside the art.
fn bent() -> Value {
    let rows: Vec<Vec<i64>> = (0..32)
        .map(|y| (0..32).map(|x| (x * 7 + y * 13) % 5 * 6).collect())
        .collect();
    json!({ "rows": rows })
}

#[test]
fn bent_ground_agrees_too() {
    let loaded = load_on(true, &scene_objects(), [6, 6], &bent());
    for (rotation, zoom) in [(0, 1.0), (1, 1.0), (2, 3.0), (3, 3.0)] {
        let mut view = loaded.view();
        view.rotation = rotation;
        view.camera.zoom = zoom;
        let prepared = loaded.prepared(&view);
        let slanted = prepared
            .scene
            .quads()
            .iter()
            .filter(|quad| {
                let [a, b, _, _] = quad.positions;
                (a[1] - b[1]).abs() > 0.01
            })
            .count();
        assert!(slanted > 100, "turn {rotation}: {slanted} slanted quads");
        check(prepared, &format!("bent, turn {rotation}, zoom {zoom}"));
    }
}

#[test]
fn z_lifts_art_and_never_brings_it_forward() {
    let mut low = placed("low", "house", [2, 2], "item", 0);
    let mut high = placed("high", "house", [2, 2], "item", 0);
    high["z"] = json!(8);
    // The later in the file is in front, whichever stands higher.
    for (objects, front) in [
        ([high.clone(), low.clone()], ["low", "high"]),
        ([low.clone(), high.clone()], ["high", "low"]),
    ] {
        let loaded = load(false, &objects, [6, 6]);
        let prepared = loaded.prepared(&loaded.view());
        let (x, y) = middle(&prepared, "low");
        let stack = prepared.stack(1, x, y + 8, 64).unwrap();
        assert_eq!(uids(&stack)[..2], front);
    }
    // The sub-layer decides before the place in the file does.
    low["sub_layer"] = json!(1);
    let loaded = load(false, &[low, high], [6, 6]);
    let prepared = loaded.prepared(&loaded.view());
    let (x, y) = middle(&prepared, "low");
    let stack = prepared.stack(1, x, y + 8, 64).unwrap();
    assert_eq!(uids(&stack)[..2], ["low", "high"]);
}

/// The middle of `uid`'s drawn quad.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn middle(prepared: &PreparedPreview, uid: &str) -> (u32, u32) {
    let quads = prepared.quads_of(&object(uid));
    let points = quads[0].positions;
    (
        f32::midpoint(points[0][0], points[2][0]) as u32,
        f32::midpoint(points[0][1], points[2][1]) as u32,
    )
}

#[test]
fn holes_tall_art_hidden_layers_and_frames_decide_what_is_in_it() {
    let loaded = load(false, &scene_objects(), [6, 6]);
    let view = loaded.view();
    let prepared = loaded.prepared(&view);
    let at = |prepared: &PreparedPreview, (x, y): (u32, u32)| {
        prepared.stack(view.frame_revision, x, y, 64).unwrap()
    };
    // The rings' hole is not them; the tower on another tile, nearer the
    // viewer, reaches over it, and the ground is last.
    let hole = middle(&prepared, "ring_a");
    assert_eq!(uids(&at(&prepared, hole)), ["tower_1", "ground"]);
    // Their rim is: the higher sub-layer first, then the later in the file.
    let rim = (hole.0 - 14, hole.1);
    assert_eq!(
        uids(&at(&prepared, rim)),
        ["ring_c", "ring_b", "ring_a", "ground"]
    );
    // A hidden layer is out of it.
    let mut hidden = view.clone();
    hidden.hidden_layers = BTreeSet::from(["item".to_owned()]);
    assert_eq!(uids(&at(&loaded.prepared(&hidden), rim)), ["ground"]);
    // The narrow frame no longer covers the middle.
    let blink = middle(&prepared, "blink_1");
    assert!(uids(&at(&prepared, blink)).contains(&"blink_1"));
    let mut later = view.clone();
    later.clock_millis = 100;
    assert!(!uids(&at(&loaded.prepared(&later), blink)).contains(&"blink_1"));
    // Placeholder art and a 2 x 2 footprint are selections like any other.
    let missing = middle(&prepared, "missing_1");
    let stack = at(&prepared, missing);
    assert!(
        uids(&stack).contains(&"missing_1") && uids(&stack).contains(&"house_1"),
        "{stack:?}"
    );
    // Nothing drawn, nothing in it.
    let empty = at(&prepared, (0, 0));
    assert_eq!(empty, PixelStack::default());
    assert_eq!(prepared.silhouette(&[]).unwrap(), None);
    assert!(prepared.quads_of(&object("nobody")).is_empty());
}

/// The silhouette shades a colour once while neighbouring pixels sample it:
/// never for one that differs in alpha alone, nor for another quad's.
#[test]
fn a_silhouette_tells_apart_colours_by_alpha_and_quads_by_their_own() {
    let shadow = placed("shadow_1", "shadow", [3, 3], "item", 0);
    let loaded = load(false, &[shadow], [6, 6]);
    let prepared = loaded.prepared(&loaded.view());
    let base = prepared.quads_of(&object("shadow_1"))[0];
    // 32 x 32 pixels from `left` on, over the art's first `part`, at `alpha`.
    let quad = |left: f32, part: f32, alpha: f32| {
        let mut quad = base;
        let right = left + 32.0;
        quad.positions = [[left, 10.0], [right, 10.0], [right, 42.0], [left, 42.0]];
        quad.uvs = [[0.0, 0.0], [part, 0.0], [part, 1.0], [0.0, 1.0]];
        quad.color[3] = alpha;
        quad
    };
    for (what, quads, width, shown) in [
        ("art", vec![quad(10.0, 1.0, 1.0)], 32, 0..8),
        // Both sample only the black part; one of them is wholly faded.
        (
            "faded, whole",
            vec![quad(10.0, 0.25, 0.0), quad(42.0, 0.25, 1.0)],
            64,
            32..64,
        ),
        (
            "whole, faded",
            vec![quad(10.0, 0.25, 1.0), quad(42.0, 0.25, 0.0)],
            64,
            0..32,
        ),
    ] {
        let silhouette = prepared.silhouette(&quads).unwrap().unwrap();
        assert_eq!((silhouette.left, silhouette.width), (10, width), "{what}");
        for (index, covered) in (0_u32..).zip(silhouette.covered) {
            assert_eq!(covered, shown.contains(&(index % width)), "{what}: {index}");
        }
    }
}

#[test]
fn the_list_is_capped_and_says_how_many_there_are() {
    let objects: Vec<Value> = (0..100)
        .map(|n| placed(&format!("ring_{n:03}"), "ring", [2, 2], "item", 0))
        .collect();
    let loaded = load(false, &objects, [6, 6]);
    let prepared = loaded.prepared(&loaded.view());
    let (x, y) = middle(&prepared, "ring_000");
    let stack = prepared.stack(1, x - 14, y, 64).unwrap();
    assert_eq!((stack.keys.len(), stack.total, stack.more()), (64, 101, 37));
    assert_eq!(stack.keys[0], object("ring_099"));
    assert_eq!(stack.keys[63], object("ring_036"));
    // The count does not depend on the cap.
    let counted = prepared.stack(1, x - 14, y, 0).unwrap();
    assert_eq!((counted.keys.len(), counted.total), (0, 101));
}

#[test]
fn a_stale_frame_and_a_pixel_outside_are_refused_as_a_pick_is() {
    let loaded = load(false, &scene_objects(), [6, 6]);
    let prepared = loaded.prepared(&loaded.view());
    for (generation, x, y) in [(2, 0, 0), (1, 224, 0), (1, 0, 208)] {
        assert_eq!(
            prepared.stack(generation, x, y, 64).unwrap_err().0,
            prepared.pick(generation, x, y, false).unwrap_err().0
        );
    }
}

/// Times a stack beside a mask at 1280 × 800 and prints one line per case.
/// ADR 0024 records its numbers.
#[test]
#[ignore = "a benchmark: run it in release with --ignored (ADR 0024)"]
fn stack_benchmark() {
    let pile = |count: usize| -> Vec<Value> {
        (0..count)
            .map(|n| placed(&format!("pile_{n:05}"), "ring", [16, 16], "item", 0))
            .collect()
    };
    // Three towers on every tile of a full view.
    let full: Vec<Value> = (0..3072_i64)
        .map(|n| {
            let at = [n % 32, n / 32 % 32];
            placed(&format!("full_{n:05}"), "tower", at, "item", 0)
        })
        .collect();
    for (name, objects) in [("pile", pile(1_000)), ("full view", full)] {
        let loaded = load(true, &objects, [32, 32]);
        let view = loaded.catalog.default_view(&loaded.world, 1280, 800, 1);
        let prepared = loaded.prepared(&view);
        let quads = prepared.scene.quads().len();
        let (x, y) = if name == "pile" {
            let (x, y) = middle(&prepared, "pile_00000");
            (x - 14, y)
        } else {
            (640, 400)
        };
        let time = |run: &dyn Fn()| {
            let mut samples: Vec<f64> = (0..15)
                .map(|_| {
                    let start = Instant::now();
                    run();
                    start.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            samples.sort_by(f64::total_cmp);
            (samples[7], samples[14])
        };
        let total = prepared.stack(1, x, y, 64).unwrap().total;
        let (stack, stack_worst) = time(&|| {
            prepared.stack(1, x, y, 64).unwrap();
        });
        let (mask, mask_worst) = time(&|| {
            prepared.pick(1, x, y, false).unwrap();
        });
        let key = prepared.stack(1, x, y, 64).unwrap().keys[0].clone();
        let (outline, _) = time(&|| {
            prepared.silhouette(&prepared.quads_of(&key)).unwrap();
        });
        println!(
            "{name}: quads={quads} under_pixel={total} stack_ms={stack:.3} (worst {stack_worst:.3}) pick_by_mask_ms={mask:.2} (worst {mask_worst:.2}) silhouette_ms={outline:.3}"
        );
    }
}
