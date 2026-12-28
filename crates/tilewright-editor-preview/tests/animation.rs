// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Animation in the preview (ADR 0023): a prototype's `animation` member
//! and a facing value's, read strictly, from frame lists and from sheets;
//! each mode at a given clock; each object's phase from a stable hash of
//! its id, and `sync`; `once` from clock 0; picking the frame drawn at the
//! clock; a view retimed without being prepared again; every frame loaded
//! with the view; and the redraw schedule.
#![allow(clippy::float_cmp)]

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fmt::Write, fs, path::Path};
use tilewright_editor_preview::{
    AnimationOf, MINIMUM_REDRAW_MILLIS, PreparedPreview, PreviewCatalog, PreviewLimits,
    SelectionKey, ViewSpec, loader, next_change, next_redraw, prepare, render_scene,
};
use tilewright_render_api::{BackendPreference, TargetDescriptor, TargetKind};
use tilewright_render_testkit::ReferenceRenderer;
use tilewright_render_world::{
    Anchor, Animation, AnimationFrame, AnimationMode, GlowEffect, TextureRef, WorldObject,
};
use tilewright_scene::{Digest256, ResourceId, SemanticId};
use tilewright_source::{SourceRoot, World};

fn put(root: &Path, path: &str, bytes: &[u8]) {
    let p = root.join(path);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}
/// An ATX1 image whose column `x` has colour `colors[x / band]`: one
/// colour for a still, or bands for a sheet's columns of frames.
fn atx(width: u32, height: u32, band: u32, colors: &[[u8; 4]]) -> Vec<u8> {
    let mut b = b"ATX1".to_vec();
    b.extend(width.to_le_bytes());
    b.extend(height.to_le_bytes());
    for _ in 0..height {
        for x in 0..width {
            b.extend(colors[(x / band) as usize % colors.len()]);
        }
    }
    b
}
fn digest(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(output, "{byte:02x}").unwrap();
    }
    output
}

const GRASS: [u8; 4] = [20, 180, 40, 255];
const GREY: [u8; 4] = [128, 128, 128, 255];
const RED: [u8; 4] = [220, 30, 40, 255];
const GREEN: [u8; 4] = [30, 200, 60, 255];
const BLUE: [u8; 4] = [30, 40, 220, 255];
const GOLD: [u8; 4] = [230, 180, 20, 255];
const WATER: [u8; 4] = [20, 60, 200, 255];
const FOAM: [u8; 4] = [200, 220, 240, 255];
const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;

/// A resource: id, size, band width and colours.
struct Art(&'static str, (u32, u32), u32, &'static [[u8; 4]]);

/// The test world: an isometric plane `main`, ground layer `floor` and
/// render layer `item`, object field `facing` (`n`, `e`, `s`, `w`). The
/// resources: `grass` and two water stills, `still` (grey), the torch
/// frames `red`, `green` and `blue` (16 × 32), `short` (16 × 16, gold),
/// `sheet`, 64 × 32 with four 16-pixel columns red, green, blue, gold, and
/// `wide`, 600 × 4, and `tower`, 16 × 160 (red).
struct Fixture {
    prototypes: Vec<Value>,
    objects: Vec<Value>,
    floor: &'static str,
    limits: PreviewLimits,
}

fn arts() -> Vec<Art> {
    vec![
        Art("grass", (32, 16), 32, &[GRASS]),
        Art("water_a", (32, 16), 32, &[WATER]),
        Art("water_b", (32, 16), 32, &[FOAM]),
        Art("still", (16, 32), 16, &[GREY]),
        Art("red", (16, 32), 16, &[RED]),
        Art("green", (16, 32), 16, &[GREEN]),
        Art("blue", (16, 32), 16, &[BLUE]),
        Art("short", (16, 16), 16, &[GOLD]),
        Art("sheet", (64, 32), 16, &[RED, GREEN, BLUE, GOLD]),
        Art("wide", (600, 4), 600, &[GOLD]),
        Art("tower", (16, 160), 16, &[RED]),
    ]
}

#[allow(clippy::needless_pass_by_value)]
fn torch(animation: Value) -> Value {
    json!({"proto": "torch", "resource": "still", "anchor": "standing", "animation": animation})
}
/// Red, green, blue for 100, 200 and 300 ms.
fn timed(mode: &str, sync: bool) -> Value {
    json!({"frames": [{"resource": "red", "millis": 100}, {"resource": "green", "millis": 200},
        {"resource": "blue", "millis": 300}], "mode": mode, "sync": sync})
}

impl Fixture {
    fn new(torch_entry: Value) -> Self {
        Self {
            prototypes: vec![
                json!({"proto": "grass", "resource": "grass", "anchor": "ground"}),
                json!({"proto": "water", "resource": "water_a", "anchor": "ground",
                    "animation": {"frames": ["water_a", "water_b"], "millis": 500, "sync": true}}),
                torch_entry,
            ],
            objects: Vec::new(),
            floor: "grass",
            limits: PreviewLimits::default(),
        }
    }
    fn with(mut self, entry: Value) -> Self {
        self.prototypes.push(entry);
        self
    }
    fn object(mut self, uid: &str, proto: &str, at: [i64; 2], facing: Option<&str>) -> Self {
        let mut object = json!({"uid": uid, "at": at, "proto": proto, "layer": "item",
            "sub_layer": 0, "z": 0});
        if let Some(value) = facing {
            object["fields"] = json!({"facing": value});
        }
        self.objects.push(object);
        self
    }
    fn write(&self) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let text = |path: &str, value: &Value| put(root, path, value.to_string().as_bytes());
        text(
            "world.jsonc",
            &json!({"format":"tilewright.world/1","profile":"profile/profile.jsonc","planes":["main"]}),
        );
        text(
            "profile/profile.jsonc",
            &json!({"format":"tilewright.profile/1","id":"animation.test","version":"1",
                "projection":{"kind": "isometric", "tile_width": 32, "tile_height": 16},
                "render_layers":["floor","item"],
                "ground_layers":["floor"],"definition_types":{"proto":{"schema":"schema/empty.jsonc"}},
                "object_fields":"schema/object.jsonc","zone_properties":"schema/empty.jsonc"}),
        );
        text(
            "profile/schema/empty.jsonc",
            &json!({"format":"tilewright.schema/1","fields":{}}),
        );
        text(
            "profile/schema/object.jsonc",
            &json!({"format": "tilewright.schema/1", "fields": {
                "facing": {"type": "string", "values": ["n", "e", "s", "w"]}}}),
        );
        text(
            "planes/main/plane.jsonc",
            &json!({"format":"tilewright.plane/1","id":"main","kind":"shared","chunk_size":32}),
        );
        text(
            "planes/main/layers/0/0_0.jsonc",
            &json!({"format":"tilewright.chunk/1","plane":"main","layer":0,"chunk":[0,0],
            "terrain":{"floor":{"palette":{"g":self.floor},"fill":"g"},"height":{"fill": 0}},
            "objects":self.objects}),
        );
        let mut resources = Vec::new();
        for Art(id, (width, height), band, colors) in arts() {
            let bytes = atx(width, height, band, colors);
            let path = format!("preview-assets/{id}.atx1");
            put(root, &path, &bytes);
            resources.push(
                json!({"id":id,"path":path,"sha256":digest(&bytes),"width":width,
                "height":height,"license":"MIT","author":"Seraphina Studios",
                "notice":"authored deterministic geometric fixture"}),
            );
        }
        for entry in &self.prototypes {
            let proto = entry["proto"].as_str().unwrap();
            text(
                &format!("defs/proto/{proto}.jsonc"),
                &json!({"format":"tilewright.def/1","type":"proto","id":proto,"fields":{}}),
            );
        }
        text(
            "preview.jsonc",
            &json!({"format":"tilewright.editor-preview/2",
                "profile":{"id":"animation.test","version":"1"},
                "view":{"plane":"main","layer":0,"bounds":[4, 4, 4, 4]},"presentation":"schematic",
                "resources":resources,"prototypes":self.prototypes,
                "editing":{"movable_uids":[],"terrain":[],"fields":[]}}),
        );
        dir
    }
}

struct Loaded {
    dir: tempfile::TempDir,
    world: World,
    catalog: PreviewCatalog,
    cache: tilewright_editor_preview::ReadyResources,
}
fn load(fixture: &Fixture) -> Result<Loaded, String> {
    let dir = fixture.write();
    let root = SourceRoot::new(dir.path());
    let world = tilewright_source::load(dir.path()).map_err(|e| format!("{e:?}"))?;
    let (catalog, cache) = loader::load(&root, &world, fixture.limits).map_err(|e| e.0)?;
    Ok(Loaded {
        dir,
        world,
        catalog,
        cache,
    })
}
impl Loaded {
    fn view(&self, clock: u64) -> ViewSpec {
        let mut view = self.catalog.default_view(&self.world, WIDTH, HEIGHT, 1);
        view.clock_millis = clock;
        view
    }
    fn at(&self, clock: u64) -> PreparedPreview {
        prepare(
            &self.world,
            &self.catalog,
            &self.cache,
            &self.view(clock),
            PreviewLimits::default(),
        )
        .unwrap()
    }
}
fn refusal(fixture: &Fixture) -> String {
    match load(fixture) {
        Ok(_) => panic!("the catalog loaded"),
        Err(error) => error,
    }
}

fn id_of(prepared: &PreparedPreview, key: &SelectionKey) -> SemanticId {
    prepared
        .picks
        .iter()
        .find(|(_, k)| *k == key)
        .map(|(id, _)| *id)
        .unwrap()
}
fn object(uid: &str) -> SelectionKey {
    SelectionKey::Object { uid: uid.into() }
}
fn frame(prepared: &PreparedPreview) -> Vec<u8> {
    let mut renderer = ReferenceRenderer::new(TargetDescriptor {
        kind: TargetKind::Offscreen,
        width: WIDTH,
        height: HEIGHT,
        backend: BackendPreference::Automatic,
    })
    .unwrap();
    render_scene(&mut renderer, &prepared.scene, prepared.resources.clone())
        .unwrap()
        .rgba8
}
/// The drawn rectangle of `key`'s quad, `[left, top, right, bottom]`.
fn rect(prepared: &PreparedPreview, key: &SelectionKey) -> [f32; 4] {
    let id = id_of(prepared, key);
    let quad = prepared
        .scene
        .quads()
        .iter()
        .find(|quad| quad.semantic_id == id)
        .unwrap();
    let xs = quad.positions.map(|p| p[0]);
    let ys = quad.positions.map(|p| p[1]);
    [
        xs.iter().copied().fold(f32::INFINITY, f32::min),
        ys.iter().copied().fold(f32::INFINITY, f32::min),
        xs.iter().copied().fold(f32::NEG_INFINITY, f32::max),
        ys.iter().copied().fold(f32::NEG_INFINITY, f32::max),
    ]
}
/// The colour drawn at the middle of `key`'s quad.
fn color_of(prepared: &PreparedPreview, key: &SelectionKey) -> [u8; 4] {
    let [left, top, right, bottom] = rect(prepared, key);
    let pixels = frame(prepared);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (x, y) = (
        f32::midpoint(left, right) as usize,
        f32::midpoint(top, bottom) as usize,
    );
    let at = (y * WIDTH as usize + x) * 4;
    pixels[at..at + 4].try_into().unwrap()
}
/// The identity the loader gives resource `name`: its place in byte
/// order, from 1.
fn resource_id(name: &str) -> tilewright_scene::ResourceId {
    let mut names: Vec<&str> = arts().iter().map(|art| art.0).collect();
    names.sort_unstable();
    let at = names.iter().position(|n| *n == name).unwrap();
    tilewright_scene::ResourceId(u64::try_from(at).unwrap() + 1)
}
/// The phase the editor gives `uid` for a period of `period` ms: the
/// first eight bytes of its SHA-256, little-endian, modulo the period.
fn phase(uid: &str, period: u64) -> u64 {
    let digest = Sha256::digest(uid.as_bytes());
    u64::from_le_bytes(digest[..8].try_into().unwrap()) % period
}

#[test]
fn the_animation_member_reads_frame_lists_and_sheets() {
    let loaded = load(
        &Fixture::new(torch(json!({"frames": ["red", {"resource": "sheet",
            "rect": [16, 0, 16, 32], "millis": 250}, {"resource": "blue"}], "millis": 120})))
        .with(
            json!({"proto": "lantern", "resource": "still", "anchor": "standing",
            "animation": {"sheet": {"resource": "sheet", "frame_size": [16, 32], "count": 4},
                "millis": 80, "mode": "ping_pong"}}),
        )
        .with(
            json!({"proto": "gapped", "resource": "still", "anchor": "standing",
            "animation": {"sheet": {"resource": "sheet", "frame_size": [15, 30], "count": 3,
                "origin": [1, 1], "spacing": [1, 0]}, "millis": 10, "mode": "once", "sync": true}}),
        ),
    )
    .unwrap();
    let lit = loaded.catalog.animation("torch").unwrap();
    let frames: Vec<_> = lit
        .frames
        .iter()
        .map(|frame| (frame.resource.as_str(), frame.rect, frame.millis))
        .collect();
    assert_eq!(
        frames,
        [
            ("red", None, 120),
            ("sheet", Some([16, 0, 16, 32]), 250),
            ("blue", None, 120)
        ]
    );
    assert_eq!(
        (lit.mode, lit.sync, lit.period_millis()),
        (AnimationMode::Loop, false, Some(490))
    );
    // A sheet's frames run across the resource; ping-pong's turn adds the
    // inner frames' durations.
    let lantern = loaded.catalog.animation("lantern").unwrap();
    let rects: Vec<_> = lantern.frames.iter().map(|frame| frame.rect).collect();
    assert_eq!(
        rects,
        [0, 16, 32, 48].map(|x| Some([x, 0, 16, 32])).to_vec()
    );
    assert_eq!(lantern.period_millis(), Some(4 * 80 + 2 * 80));
    // Origin and spacing: 15-pixel frames from x 1, one texel apart.
    let gapped = loaded.catalog.animation("gapped").unwrap();
    let rects: Vec<_> = gapped.frames.iter().map(|frame| frame.rect).collect();
    assert_eq!(
        rects,
        [
            Some([1, 1, 15, 30]),
            Some([17, 1, 15, 30]),
            Some([33, 1, 15, 30])
        ]
    );
    assert_eq!((gapped.mode, gapped.sync), (AnimationMode::Once, true));
    assert!(loaded.catalog.animation("grass").is_none());
    assert!(loaded.catalog.animates());
    // The longest period of the catalog: the water's 1,000 ms.
    assert_eq!(loaded.catalog.longest_period(), Some(1_000));
    // Several rows: five 16-pixel frames of a 64-pixel sheet wrap, and
    // the fifth starts the second row, which the 32-pixel sheet lacks.
    let error = refusal(&Fixture::new(torch(json!({"sheet": {"resource": "sheet",
        "frame_size": [16, 16], "count": 9}, "millis": 10}))));
    assert!(
        error.contains("prototype torch: animation sheet frame 8 does not lie inside its resource"),
        "{error}"
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn the_animation_member_refuses_what_it_cannot_draw() {
    for (bad, words) in [
        (json!("red"), "must be an object with frames or sheet"),
        (json!({"frames": ["red"], "speed": 2}), "must be an object"),
        (
            json!({"millis": 10}),
            "must be an object with frames or sheet",
        ),
        (
            json!({"frames": ["red"], "sheet": {"resource": "sheet", "frame_size": [16, 32], "count": 1}}),
            "must be an object with frames or sheet",
        ),
        (json!({"frames": []}), "frames must list 1 to 256 frames"),
        (
            json!({"frames": vec!["red"; 257], "millis": 1}),
            "frames must list 1 to 256 frames",
        ),
        (
            json!({"frames": ["red", "nothing"], "millis": 10}),
            "frames[1] must name a catalog resource",
        ),
        (
            json!({"frames": [{"resource": "red", "size": 2}]}),
            "frames[0] must be a resource id or an object",
        ),
        (json!({"frames": [3]}), "frames[0] must be a resource id"),
        (
            json!({"frames": [{"resource": "red", "rect": [0, 0, 0, 4]}]}),
            "frames[0] rect must be [x, y, width, height]",
        ),
        (
            json!({"frames": [{"resource": "red", "rect": [8, 0, 16, 32]}]}),
            "frames[0]: rect is empty or does not lie inside its texture",
        ),
        (
            json!({"frames": ["red", "green"], "millis": 0}),
            "millis must be an integer from 1 to 60000",
        ),
        (
            json!({"frames": [{"resource": "red", "millis": 60_001}]}),
            "frames[0] millis must be an integer from 1 to 60000",
        ),
        (
            json!({"frames": [{"resource": "red", "millis": 10}, "green"]}),
            "frames[1]: lasts 0 ms while other frames last longer",
        ),
        (
            json!({"frames": [{"resource": "red", "millis": 10}, "green"], "mode": "once"}),
            "mode once needs every frame to last at least 1 ms: frames[1]",
        ),
        (
            json!({"frames": ["red"], "mode": "bounce"}),
            "mode must be loop, ping_pong or once",
        ),
        (
            json!({"frames": ["red"], "sync": 1}),
            "sync must be true or false",
        ),
        (
            json!({"sheet": {"resource": "sheet", "frame_size": [16, 32]}}),
            "sheet must be an object with resource, frame_size and count",
        ),
        (
            json!({"sheet": {"resource": "sheet", "frame_size": [0, 32], "count": 1}}),
            "sheet frame_size must be two integers from 1",
        ),
        (
            json!({"sheet": {"resource": "sheet", "frame_size": [16, 32], "count": 0}}),
            "sheet count must be an integer from 1 to 256",
        ),
        (
            json!({"sheet": {"resource": "sheet", "frame_size": [65, 32], "count": 1}}),
            "leave no frame across the resource",
        ),
        (
            json!({"sheet": {"resource": "sheet", "frame_size": [16, 32], "count": 2, "origin": [0, 1]}, "millis": 5}),
            "sheet frame 0 does not lie inside its resource",
        ),
    ] {
        let Err(error) = load(&Fixture::new(torch(bad.clone()))) else {
            panic!("{bad} loaded");
        };
        assert!(
            error.contains("prototype torch: animation") && error.contains(words),
            "{bad}: {error}"
        );
    }
    // Every frame shares the entry's pivot: a pivot needs frames of one size.
    let mut entry = torch(json!({"frames": ["red", "short"], "millis": 10}));
    entry["pivot"] = json!([8, 30]);
    let error = refusal(&Fixture::new(entry));
    assert!(
        error.contains("prototype torch: animation frames differ in size"),
        "{error}"
    );
    let mut entry = torch(json!({"frames": ["red", "blue"], "millis": 10}));
    entry["pivot"] = json!([8, 30]);
    load(&Fixture::new(entry)).unwrap();
    // Every frame size passes the span check at the entry's scale.
    let mut entry = torch(json!({"frames": ["red", "wide"], "millis": 10}));
    entry["scale"] = json!(16);
    let error = refusal(&Fixture::new(entry));
    assert!(
        error.contains("prototype torch: animation frames[1]: at scale 16 its art is")
            && error.contains("over the renderer's limit"),
        "{error}"
    );
    // A facing value's animation names the value.
    let error = refusal(&Fixture::new(json!({"proto": "torch", "resource": "still",
        "anchor": "standing", "facing": {"field": "facing",
        "resources": {"n": "red", "e": {"frames": ["red", "nothing"], "millis": 5}}}})));
    assert!(
        error.contains("prototype torch: facing e animation frames[1] must name"),
        "{error}"
    );
    // The art of one animation must fit the art budget on its own.
    let mut fixture = Fixture::new(torch(json!({"frames": ["red", "green"], "millis": 5})));
    fixture.prototypes.remove(1);
    fixture.limits.maximum_total_resource_bytes = 3_000;
    let error = refusal(&fixture);
    assert!(
        error.contains("prototype torch: animation art is 5 KiB, over the 2 KiB budget"),
        "{error}"
    );
}

#[test]
fn each_mode_shows_its_frame_at_the_clock() {
    let cases = [
        // Loop: 0–100 red, 100–300 green, 300–600 blue, then again.
        (
            "loop",
            [
                (0, RED),
                (99, RED),
                (100, GREEN),
                (300, BLUE),
                (599, BLUE),
                (600, RED),
                (700, GREEN),
            ],
        ),
        // Ping-pong: back through green only, 600–800; a turn is 800 ms.
        (
            "ping_pong",
            [
                (0, RED),
                (100, GREEN),
                (300, BLUE),
                (600, GREEN),
                (799, GREEN),
                (800, RED),
                (900, GREEN),
            ],
        ),
        // Once: then blue for good.
        (
            "once",
            [
                (0, RED),
                (100, GREEN),
                (300, BLUE),
                (600, BLUE),
                (1_000, BLUE),
                (60_000, BLUE),
                (u64::MAX, BLUE),
            ],
        ),
    ];
    for (mode, clocks) in cases {
        let loaded =
            load(&Fixture::new(torch(timed(mode, true))).object("t", "torch", [5, 5], None))
                .unwrap();
        for (clock, color) in clocks {
            assert_eq!(
                color_of(&loaded.at(clock), &object("t")),
                color,
                "{mode} at {clock}"
            );
        }
    }
}

#[test]
fn sheet_frames_draw_their_rectangle_at_the_frame_s_size() {
    let loaded = load(
        &Fixture::new(torch(
            json!({"sheet": {"resource": "sheet", "frame_size": [16, 32],
            "count": 4}, "millis": 50, "sync": true}),
        ))
        .object("t", "torch", [5, 5], None),
    )
    .unwrap();
    for (clock, color) in [(0, RED), (50, GREEN), (100, BLUE), (150, GOLD), (200, RED)] {
        let prepared = loaded.at(clock);
        assert_eq!(color_of(&prepared, &object("t")), color, "at {clock}");
        // Drawn 16 × 32, the frame, never the 64-pixel sheet.
        let [left, top, right, bottom] = rect(&prepared, &object("t"));
        assert_eq!((right - left, bottom - top), (16.0, 32.0));
    }
}

#[test]
fn each_object_is_offset_by_a_hash_of_its_id_unless_synced() {
    let uids = ["a", "b", "c", "d", "e", "f"];
    let place = |fixture: Fixture| {
        uids.iter().enumerate().fold(fixture, |fixture, (i, uid)| {
            fixture.object(
                uid,
                "torch",
                [
                    4 + i64::try_from(i % 4).unwrap(),
                    4 + i64::try_from(i / 4).unwrap(),
                ],
                None,
            )
        })
    };
    let loaded = load(&place(Fixture::new(torch(timed("loop", false))))).unwrap();
    let lit = loaded.catalog.animation("torch").unwrap();
    let color = |time: u64| match time % 600 {
        0..100 => RED,
        100..300 => GREEN,
        _ => BLUE,
    };
    for clock in [0, 250, 1_234] {
        let prepared = loaded.at(clock);
        for (index, uid) in uids.into_iter().enumerate() {
            let offset = phase(uid, 600);
            assert_eq!(u64::from(lit.phase_for(uid.as_bytes())), offset);
            assert_eq!(
                color_of(&prepared, &object(uid)),
                color(clock + offset),
                "object {index} at {clock}"
            );
        }
    }
    // The hash spreads the six over more than one frame at clock 0.
    let first = loaded.at(0);
    let shown: std::collections::BTreeSet<_> = uids
        .iter()
        .map(|uid| color_of(&first, &object(uid)))
        .collect();
    assert!(shown.len() > 1);
    // With sync, all show the same frame at every clock.
    let synced = load(&place(Fixture::new(torch(timed("loop", true))))).unwrap();
    for clock in [0, 250, 1_234] {
        let prepared = synced.at(clock);
        for (index, uid) in uids.into_iter().enumerate() {
            assert_eq!(
                color_of(&prepared, &object(uid)),
                color(clock),
                "object {index} at {clock}"
            );
        }
    }
    // Terrain cells animate too, keyed by where they are; the water here
    // is synced, so every cell shows one frame.
    let mut fixture = Fixture::new(torch(timed("loop", true)));
    fixture.floor = "water";
    let water = load(&fixture).unwrap();
    let cell = SelectionKey::Cell {
        plane: "main".into(),
        layer: 0,
        grid: "floor".into(),
        x: 5,
        y: 5,
    };
    assert_eq!(color_of(&water.at(0), &cell), WATER);
    assert_eq!(color_of(&water.at(500), &cell), FOAM);
    assert_eq!(color_of(&water.at(1_000), &cell), WATER);
}

#[test]
fn once_ignores_the_phase_and_runs_from_clock_0() {
    let loaded = load(
        &Fixture::new(torch(timed("once", false)))
            .object("a", "torch", [5, 5], None)
            .object("b", "torch", [6, 5], None),
    )
    .unwrap();
    let lit = loaded.catalog.animation("torch").unwrap();
    assert_eq!(lit.phase_for(b"a"), 0);
    for (clock, color) in [(0, RED), (150, GREEN), (450, BLUE), (10_000, BLUE)] {
        let prepared = loaded.at(clock);
        assert_eq!(color_of(&prepared, &object("a")), color);
        assert_eq!(color_of(&prepared, &object("b")), color);
    }
    // Held on its last frame, it never changes again.
    assert_eq!(loaded.at(0).next_change(0), Some(100));
    assert_eq!(loaded.at(600).next_change(600), None);
}

#[test]
fn a_facing_value_may_map_to_an_animation() {
    let entry = json!({"proto": "torch", "resource": "still", "anchor": "standing",
        "facing": {"field": "facing", "order": ["n", "e", "s", "w"],
            "resources": {"n": "blue", "e": {"frames": ["red", "green"], "millis": 100,
                "sync": true}}}});
    let loaded = load(
        &Fixture::new(entry)
            .object("north", "torch", [5, 5], Some("n"))
            .object("east", "torch", [6, 5], Some("e")),
    )
    .unwrap();
    let member = loaded.catalog.facing("torch").unwrap();
    assert!(member.has_art("e") && member.offers("e") && !member.has_art("s"));
    assert_eq!(member.cycle(), ["n", "e", "s", "w"]);
    assert_eq!(member.mapped(), ["e", "n"]);
    assert_eq!(member.unmapped_in_order(), ["s", "w"]);
    assert!(loaded.catalog.animates());
    assert_eq!(
        loaded
            .catalog
            .animations()
            .map(|(p, v, _)| (p, v))
            .collect::<Vec<_>>(),
        [
            ("torch", AnimationOf::Facing("e")),
            ("water", AnimationOf::Entry)
        ]
    );
    for (clock, east) in [(0, RED), (100, GREEN), (200, RED)] {
        let prepared = loaded.at(clock);
        assert_eq!(color_of(&prepared, &object("north")), BLUE, "at {clock}");
        assert_eq!(color_of(&prepared, &object("east")), east, "at {clock}");
    }
    // Turned a quarter, `n` is seen as `e` and animates; `e` as `s`, which
    // has no art, draws the still default.
    let mut view = loaded.view(100);
    view.rotation = 1;
    let turned = prepare(
        &loaded.world,
        &loaded.catalog,
        &loaded.cache,
        &view,
        PreviewLimits::default(),
    )
    .unwrap();
    assert_eq!(color_of(&turned, &object("north")), GREEN);
    assert_eq!(color_of(&turned, &object("east")), GREY);
    // A facing with an entry animation: a value with art draws it, an
    // object without a value the entry's animation.
    let mut entry = torch(timed("loop", true));
    entry["facing"] = json!({"field": "facing", "resources": {"n": "blue"}});
    let loaded = load(
        &Fixture::new(entry)
            .object("north", "torch", [5, 5], Some("n"))
            .object("plain", "torch", [6, 5], None),
    )
    .unwrap();
    let prepared = loaded.at(150);
    assert_eq!(color_of(&prepared, &object("north")), BLUE);
    assert_eq!(color_of(&prepared, &object("plain")), GREEN);
}

#[test]
fn picking_uses_the_frame_drawn_at_the_clock() {
    // A 16 × 16 frame, then a 16 × 32 one: the pixel 24 above the foot is
    // the torch only while the tall frame shows.
    let loaded = load(
        &Fixture::new(torch(
            json!({"frames": [{"resource": "short", "millis": 100},
            {"resource": "red", "millis": 100}], "sync": true}),
        ))
        .object("t", "torch", [5, 5], None),
    )
    .unwrap();
    let tall = loaded.at(100);
    let [left, top, right, bottom] = rect(&tall, &object("t"));
    assert_eq!((right - left, bottom - top), (16.0, 32.0));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (x, y) = (f32::midpoint(left, right) as u32, (bottom - 24.0) as u32);
    assert_eq!(tall.pick(1, x, y, false).unwrap(), Some(object("t")));
    let short = loaded.at(0);
    assert_ne!(short.pick(1, x, y, false).unwrap(), Some(object("t")));
    // Retimed in place, the same pixel follows the frame.
    let mut retimed = loaded.at(0);
    retimed.retime(150).unwrap();
    assert_eq!(retimed.pick(1, x, y, false).unwrap(), Some(object("t")));
    retimed.retime(200).unwrap();
    assert_ne!(retimed.pick(1, x, y, false).unwrap(), Some(object("t")));
    // Culling reaches as far as the largest frame: the cull uses it, and
    // the view of either frame keeps the object.
    assert!(short.picks.values().any(|key| *key == object("t")));
}

#[test]
fn retiming_a_view_is_preparing_it_at_that_clock() {
    let loaded = load(
        &Fixture::new(torch(timed("ping_pong", false)))
            .object("a", "torch", [5, 5], None)
            .object("b", "torch", [6, 6], None),
    )
    .unwrap();
    let mut retimed = loaded.at(0);
    let slots = retimed.cell_slots().cloned();
    for clock in [0, 1, 99, 100, 599, 600, 799, 800, 12_345, u64::MAX] {
        retimed.retime(clock).unwrap();
        let fresh = loaded.at(clock);
        assert_eq!(retimed.scene, fresh.scene, "at {clock}");
        assert_eq!(retimed.clock_millis(), clock);
        assert_eq!(retimed.picks, fresh.picks);
        // The cell slots do not depend on the clock.
        assert_eq!(fresh.cell_slots().cloned(), slots, "at {clock}");
    }
}

#[test]
fn a_view_without_animation_is_the_view_as_before() {
    // A catalog with no animation member: every clock draws the same.
    let mut fixture =
        Fixture::new(json!({"proto": "torch", "resource": "still", "anchor": "standing"}));
    fixture.prototypes.remove(1);
    let loaded = load(&fixture.object("t", "torch", [5, 5], None)).unwrap();
    assert!(!loaded.catalog.animates());
    assert_eq!(loaded.catalog.longest_period(), None);
    let at_zero = loaded.at(0);
    assert_eq!(at_zero.clock_millis(), 0);
    assert_eq!(at_zero.next_change(0), None);
    assert_eq!(at_zero.longest_period(), None);
    let later = loaded.at(5_000);
    assert_eq!(frame(&at_zero), frame(&later));
    // A one-frame animation that only cuts a rectangle is a still.
    let still = load(
        &Fixture::new(torch(
            json!({"frames": [{"resource": "sheet", "rect": [48, 0, 16, 32]}]}),
        ))
        .object("t", "torch", [5, 5], None),
    )
    .unwrap();
    assert!(!still.catalog.animation("torch").unwrap().moves());
    assert_eq!(color_of(&still.at(0), &object("t")), GOLD);
    assert_eq!(still.at(0).next_change(0), None);
}

#[test]
fn every_frame_loads_with_the_view_and_counts_against_the_budget() {
    // A budget under the whole catalog's art, so art loads on demand, but
    // over what the view draws.
    let mut fixture = Fixture::new(torch(timed("loop", true))).object("t", "torch", [5, 5], None);
    fixture.limits.maximum_total_resource_bytes = 12_000;
    let loaded = load(&fixture).unwrap();
    assert_eq!(loaded.cache.loaded().1, 0);
    let root = SourceRoot::new(loaded.dir.path());
    let prepared = loader::prepare_view(
        &root,
        &loaded.world,
        &loaded.catalog,
        &loaded.cache,
        &loaded.view(0),
        fixture.limits,
    )
    .unwrap();
    // Grass, and the three torch frames, though only red is drawn now.
    let (bytes, count, broken) = loaded.cache.loaded();
    assert_eq!((count, broken), (4, 0));
    assert_eq!(bytes, (32 * 16 + 3 * 16 * 32) * 4 + 4 * 12);
    let mut retimed = prepared;
    retimed.retime(350).unwrap();
    assert_eq!(color_of(&retimed, &object("t")), BLUE);
    // A broken frame draws the object as broken placeholder art.
    fs::write(loaded.dir.path().join("preview-assets/green.atx1"), b"ATX1").unwrap();
    let fresh = load(&fixture).unwrap();
    let root = SourceRoot::new(fresh.dir.path());
    fs::write(fresh.dir.path().join("preview-assets/green.atx1"), b"ATX1").unwrap();
    let prepared = loader::prepare_view(
        &root,
        &fresh.world,
        &fresh.catalog,
        &fresh.cache,
        &fresh.view(0),
        fixture.limits,
    )
    .unwrap();
    assert!(
        prepared
            .diagnostics
            .iter()
            .any(|d| d.code == "preview.broken-art"),
        "{:?}",
        prepared.diagnostics
    );
    assert_eq!(prepared.next_change(0), None);
}

fn texture(id: u64) -> TextureRef {
    TextureRef {
        id: ResourceId(id),
        revision: 1,
        digest: Digest256([1; 32]),
        width: 8,
        height: 8,
    }
}
fn thing(animation: Animation) -> WorldObject {
    WorldObject {
        animation,
        ..WorldObject::new(SemanticId(1), [0, 0], 0, Anchor::Standing, texture(1))
    }
}

#[test]
fn the_redraw_schedule_wakes_at_the_earliest_change_and_never_when_still() {
    let fast = thing(Animation {
        frames: vec![
            AnimationFrame::whole(texture(1), 40),
            AnimationFrame::whole(texture(2), 60),
        ],
        mode: AnimationMode::Loop,
        phase_millis: 15,
    });
    let slow = thing(Animation::uniform([texture(1), texture(2)], 250, 0));
    let held = thing(Animation {
        mode: AnimationMode::Once,
        ..Animation::uniform([texture(1), texture(2)], 100, 0)
    });
    let still = thing(Animation::still(texture(1)));
    // The earliest change across the objects: the fast one's, with its phase.
    assert_eq!(next_change([&fast, &slow, &still], 0), Some(25));
    assert_eq!(next_change([&fast, &slow, &still], 25), Some(85));
    assert_eq!(next_change([&slow, &still], 0), Some(250));
    // Still objects, and a once animation held on its last frame, never.
    assert_eq!(next_change([&still], 0), None);
    assert_eq!(next_change([&held, &still], 100), None);
    assert_eq!(next_change([&held], 50), Some(100));
    assert_eq!(next_change(std::iter::empty(), 0), None);
    // A pulsing glow changes every millisecond; a steady one never.
    let mut glowing = still.clone();
    glowing.glow = Some(GlowEffect {
        color: [1.0, 1.0, 0.0, 1.0],
        radius_px: 2.0,
        pulse_millis: 900,
    });
    assert_eq!(next_change([&slow, &glowing], 10), Some(11));
    glowing.glow = glowing.glow.map(|glow| GlowEffect {
        pulse_millis: 0,
        ..glow
    });
    assert_eq!(next_change([&glowing], 10), None);
    // The redraw: at the change, never sooner than the rate cap after the
    // last, and never while paused or still.
    assert_eq!(next_redraw(Some(250), true, 0), Some(250));
    assert_eq!(
        next_redraw(Some(11), true, 10),
        Some(10 + MINIMUM_REDRAW_MILLIS)
    );
    assert_eq!(next_redraw(Some(250), false, 0), None);
    assert_eq!(next_redraw(None, true, 0), None);
    assert_eq!(next_redraw(Some(u64::MAX), true, u64::MAX), Some(u64::MAX));
}

#[test]
fn unsynced_terrain_cells_keep_their_phase_in_every_turn() {
    let mut fixture = Fixture::new(torch(timed("loop", true))).with(json!({"proto": "pond",
        "resource": "water_a", "anchor": "ground",
        "animation": {"frames": ["water_a", "water_b"], "millis": 500}}));
    fixture.floor = "pond";
    let loaded = load(&fixture).unwrap();
    let cell = |x: i64, y: i64| SelectionKey::Cell {
        plane: "main".into(),
        layer: 0,
        grid: "floor".into(),
        x,
        y,
    };
    // Water for 500 ms, then foam, from each cell's phase: SHA-256 of its
    // plane, layer, grid and plane tile, never of where a turn draws it.
    let expected = |x: i64, y: i64, clock: u64| {
        let key = format!("main\0{}\0floor\0{x}\0{y}", 0);
        if (clock + phase(&key, 1_000)) % 1_000 < 500 {
            WATER
        } else {
            FOAM
        }
    };
    let cells = [[4, 4], [5, 4], [6, 5], [7, 7], [4, 7]];
    let mut shown = std::collections::BTreeSet::new();
    for rotation in 0..4 {
        for clock in [0, 300, 777] {
            let mut view = loaded.view(clock);
            view.rotation = rotation;
            let prepared = prepare(
                &loaded.world,
                &loaded.catalog,
                &loaded.cache,
                &view,
                PreviewLimits::default(),
            )
            .unwrap();
            for [x, y] in cells {
                // Opaque ground overlaps its neighbours on screen, so the
                // frame is read from the cell's quad, not its pixels.
                let id = id_of(&prepared, &cell(x, y));
                let quad = prepared
                    .scene
                    .quads()
                    .iter()
                    .find(|quad| quad.semantic_id == id);
                let color = if quad.unwrap().resource_id == resource_id("water_a") {
                    WATER
                } else {
                    FOAM
                };
                assert_eq!(
                    color,
                    expected(x, y, clock),
                    "cell {x},{y} turn {rotation} at {clock}"
                );
                shown.insert(color);
            }
        }
    }
    // Unsynced, the cells do not all show one frame.
    assert_eq!(shown.len(), 2);
}

#[test]
fn retiming_works_the_cell_slots_out_again_for_art_at_the_view_s_edge() {
    // A sign left of the viewport: its short frame is wholly outside the
    // viewport, so the renderer drops that quad, while its wide frame
    // reaches in. With the floor layer hidden (the cell grid stays), a
    // cell after the sign in the draw order takes the sign's quad as its
    // slot when it is drawn, so the slots depend on the clock.
    let entry = torch(json!({"frames": [{"resource": "short", "millis": 100},
        {"resource": "wide", "millis": 100}], "sync": true}));
    let at_clock = |loaded: &Loaded, clock: u64| {
        let mut view = loaded.view(clock);
        view.hidden_layers.insert("floor".into());
        prepare(
            &loaded.world,
            &loaded.catalog,
            &loaded.cache,
            &view,
            PreviewLimits::default(),
        )
        .unwrap()
    };
    let found = (0..4)
        .flat_map(|x| (8..16).map(move |y| [x, y]))
        .find_map(|at| {
            let loaded = load(&Fixture::new(entry.clone()).object("t", "torch", at, None)).ok()?;
            let (short, wide) = (at_clock(&loaded, 0), at_clock(&loaded, 100));
            (short.cell_slots().is_some() && short.cell_slots() != wide.cell_slots())
                .then_some(loaded)
        });
    let loaded = found.expect("a tile where the sign's frame changes the cell slots");
    let mut retimed = at_clock(&loaded, 0);
    let mut epoch = retimed.scene_epoch();
    assert_eq!(epoch, 0);
    for clock in [100, 0, 150, 250, 260] {
        // Asked for first, so a stale answer would be kept.
        let before = retimed.cell_slots().cloned();
        retimed.retime(clock).unwrap();
        let fresh = at_clock(&loaded, clock);
        assert_eq!(retimed.scene, fresh.scene, "at {clock}");
        assert_eq!(retimed.cell_slots(), fresh.cell_slots(), "at {clock}");
        // The epoch steps exactly when the drawn quads changed.
        let changed = before.as_ref() != fresh.cell_slots();
        assert_eq!(retimed.scene_epoch() > epoch, changed, "at {clock}");
        epoch = retimed.scene_epoch();
    }
    // 260 is in the same frame as 250: nothing changed.
    assert_eq!(epoch, 4);
}

#[test]
fn a_view_past_the_renderer_s_frame_bound_is_refused_in_the_editor_s_words() {
    let fixture = Fixture::new(torch(
        json!({"frames": ["red", "green", "blue"], "millis": 5}),
    ))
    .object("a", "torch", [5, 5], None)
    .object("b", "torch", [6, 6], None);
    let loaded = load(&fixture).unwrap();
    let mut limits = PreviewLimits::default();
    // Twice 10 quads: the 16 cells and two torches of three frames are 22.
    limits.scene.maximum_quads = 10;
    let error = prepare(
        &loaded.world,
        &loaded.catalog,
        &loaded.cache,
        &loaded.view(0),
        limits,
    )
    .err()
    .unwrap()
    .0;
    assert_eq!(
        error,
        "the view's animations list more than 20 frames, the renderer's bound: animate fewer objects or with fewer frames, give the catalog a smaller view.bounds, render a smaller region, or hide a render layer"
    );
}
