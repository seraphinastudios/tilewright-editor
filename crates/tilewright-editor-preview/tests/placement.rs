// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A prototype's `pivot`, `scale` and `footprint`, culling by what a view
//! draws, ground objects with a `z`, ground art at its own size and the
//! profile's render-layer order (ADR 0021).
// Placement is exact: positions are whole or half pixels.
#![allow(clippy::float_cmp)]

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fmt::Write, fs, path::Path};
use tilewright_editor_preview::{
    Placement, PreparedPreview, PreviewCatalog, PreviewLimits, SelectionKey, loader, prepare,
    render_scene,
};
use tilewright_render_api::{BackendPreference, TargetDescriptor, TargetKind};
use tilewright_render_testkit::ReferenceRenderer;
use tilewright_scene::SemanticId;
use tilewright_source::{SourceRoot, World};

fn put(root: &Path, path: &str, text: &str) {
    let p = root.join(path);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}
fn atx(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let mut b = b"ATX1".to_vec();
    b.extend(width.to_le_bytes());
    b.extend(height.to_le_bytes());
    for _ in 0..width * height {
        b.extend(color);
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

/// A prototype of the test world: its id, art size and colour, anchor and
/// extra catalog members.
struct Proto {
    id: &'static str,
    size: (u32, u32),
    color: [u8; 4],
    anchor: &'static str,
    members: Value,
}
fn proto(id: &'static str, size: (u32, u32), color: [u8; 4], anchor: &'static str) -> Proto {
    Proto {
        id,
        size,
        color,
        anchor,
        members: json!({}),
    }
}

/// The test world.
struct Fixture {
    projection: Value,
    render_layers: Vec<&'static str>,
    ground_layers: Vec<&'static str>,
    protos: Vec<Proto>,
    objects: Vec<Value>,
    bounds: [i64; 4],
    format: &'static str,
    /// The chunk's `height` grid.
    height: Value,
    layer: i32,
    layer_height: Option<u32>,
}

impl Fixture {
    fn new(iso: bool, protos: Vec<Proto>) -> Self {
        let projection = if iso {
            json!({"kind":"isometric","tile_width":32,"tile_height":16})
        } else {
            json!({"kind":"top_down","tile_size":32})
        };
        let mut all = vec![proto(
            "grass",
            if iso { (32, 16) } else { (32, 32) },
            GRASS,
            "ground",
        )];
        all.extend(protos);
        Self {
            projection,
            render_layers: vec!["floor", "item"],
            ground_layers: vec!["floor"],
            protos: all,
            objects: Vec::new(),
            bounds: [0, 0, 4, 4],
            format: "tilewright.editor-preview/1",
            height: json!({"fill": 0}),
            layer: 0,
            layer_height: None,
        }
    }
    fn object(mut self, uid: &str, proto: &str, at: [i64; 2], layer: &str, z: i64) -> Self {
        self.objects
            .push(json!({"uid":uid,"at":at,"proto":proto,"layer":layer,"sub_layer":0,"z":z}));
        self
    }
    /// The world on disk and its catalog's JSON.
    fn write(&self) -> (tempfile::TempDir, SourceRoot, World, Value) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        put(
            root,
            "world.jsonc",
            r#"{"format":"tilewright.world/1","profile":"profile/profile.jsonc","planes":["main"]}"#,
        );
        let mut profile = json!({"format":"tilewright.profile/1","id":"placement.test","version":"1","projection":self.projection,"render_layers":self.render_layers,"ground_layers":self.ground_layers,"definition_types":{"proto":{"schema":"schema/empty.jsonc"}},"object_fields":"schema/empty.jsonc","zone_properties":"schema/empty.jsonc"});
        if let Some(height) = self.layer_height {
            profile["layer_height"] = json!(height);
        }
        put(root, "profile/profile.jsonc", &profile.to_string());
        put(
            root,
            "profile/schema/empty.jsonc",
            r#"{"format":"tilewright.schema/1","fields":{}}"#,
        );
        put(
            root,
            "planes/main/plane.jsonc",
            r#"{"format":"tilewright.plane/1","id":"main","kind":"shared","chunk_size":32}"#,
        );
        let chunk = json!({"format":"tilewright.chunk/1","plane":"main","layer":self.layer,"chunk":[0,0],"terrain":{self.ground_layers[0]:{"palette":{"g":"grass"},"fill":"g"},"height":self.height},"objects":self.objects});
        put(
            root,
            &format!("planes/main/layers/{}/0_0.jsonc", self.layer),
            &chunk.to_string(),
        );
        let mut resources = Vec::new();
        let mut prototypes = Vec::new();
        for p in &self.protos {
            put(
                root,
                &format!("defs/proto/{}.jsonc", p.id),
                &json!({"format":"tilewright.def/1","type":"proto","id":p.id,"fields":{}})
                    .to_string(),
            );
            let bytes = atx(p.size.0, p.size.1, p.color);
            let path = format!("preview-assets/{}.atx1", p.id);
            fs::create_dir_all(root.join("preview-assets")).unwrap();
            fs::write(root.join(&path), &bytes).unwrap();
            resources.push(json!({"id":p.id,"path":path,"sha256":digest(&bytes),"width":p.size.0,"height":p.size.1,"license":"MIT","author":"Seraphina Studios","notice":"authored deterministic geometric fixture"}));
            let mut entry = json!({"proto":p.id,"resource":p.id,"anchor":p.anchor});
            for (key, value) in p.members.as_object().unwrap() {
                entry[key] = value.clone();
            }
            prototypes.push(entry);
        }
        let catalog = json!({"format":self.format,"profile":{"id":"placement.test","version":"1"},"view":{"plane":"main","layer":self.layer,"bounds":self.bounds},"presentation":"schematic","resources":resources,"prototypes":prototypes,"editing":{"movable_uids":[],"terrain":[],"fields":[]}});
        put(root, "preview.jsonc", &catalog.to_string());
        let source = SourceRoot::new(root);
        let world = tilewright_source::load(root).unwrap();
        (dir, source, world, catalog)
    }
}

fn loaded(
    fixture: &Fixture,
) -> Result<(tempfile::TempDir, World, PreviewCatalog, PreparedPreview), String> {
    loaded_with(fixture, PreviewLimits::default(), |_| {})
}
/// [`loaded`] under `limits`, with `change` applied to the world's files
/// before it loads.
fn loaded_with(
    fixture: &Fixture,
    limits: PreviewLimits,
    change: impl FnOnce(&Path),
) -> Result<(tempfile::TempDir, World, PreviewCatalog, PreparedPreview), String> {
    let (dir, _, _, _) = fixture.write();
    change(dir.path());
    let root = SourceRoot::new(dir.path());
    let world = tilewright_source::load(dir.path()).map_err(|e| format!("{e:?}"))?;
    let (catalog, cache) = loader::load(&root, &world, limits).map_err(|e| e.0)?;
    let view = catalog.default_view(&world, 320, 240, 1);
    let prepared = prepare(&world, &catalog, &cache, &view, limits).map_err(|e| e.0)?;
    Ok((dir, world, catalog, prepared))
}
fn prepared(fixture: &Fixture) -> PreparedPreview {
    loaded(fixture).unwrap().3
}
fn refusal(fixture: &Fixture) -> String {
    match loaded(fixture) {
        Ok(_) => panic!("the catalog loaded"),
        Err(error) => error,
    }
}

fn id_of(prepared: &PreparedPreview, uid: &str) -> Option<SemanticId> {
    prepared
        .picks
        .iter()
        .find(|(_, key)| **key == SelectionKey::Object { uid: uid.into() })
        .map(|(id, _)| *id)
}
/// The drawn rectangle of `uid`'s art, `[left, top, right, bottom]`.
fn rect(prepared: &PreparedPreview, uid: &str) -> [f32; 4] {
    let id = id_of(prepared, uid).unwrap();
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
fn frame(prepared: &PreparedPreview) -> Vec<u8> {
    let mut renderer = ReferenceRenderer::new(TargetDescriptor {
        kind: TargetKind::Offscreen,
        width: 320,
        height: 240,
        backend: BackendPreference::Automatic,
    })
    .unwrap();
    render_scene(&mut renderer, &prepared.scene, prepared.resources.clone())
        .unwrap()
        .rgba8
}
/// The bounding box of the pixels of `color`, `[left, top, right, bottom]`
/// with the ends exclusive.
fn painted(rgba: &[u8], color: [u8; 4]) -> Option<[u32; 4]> {
    let mut found: Option<[u32; 4]> = None;
    for (index, pixel) in rgba.chunks_exact(4).enumerate() {
        if pixel == color {
            let index = u32::try_from(index).unwrap();
            let (x, y) = (index % 320, index / 320);
            let b = found.get_or_insert([x, y, x + 1, y + 1]);
            *b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
        }
    }
    found
}

const RED: [u8; 4] = [220, 30, 40, 255];
const BLUE: [u8; 4] = [30, 40, 220, 255];
const GOLD: [u8; 4] = [230, 180, 20, 255];

fn with(mut proto: Proto, members: Value) -> Proto {
    proto.members = members;
    proto
}

#[test]
fn each_member_is_read_strictly_in_both_formats() {
    let sprite = || proto("marker", (16, 32), RED, "standing");
    for format in ["tilewright.editor-preview/1", "tilewright.editor-preview/2"] {
        for members in [
            json!({"pivot": [8, 32]}),
            json!({"pivot": [3.5, -10]}),
            json!({"scale": 2}),
            json!({"scale": 0.25}),
            json!({"scale": 0.015_625}),
            json!({"scale": 16}),
            json!({"footprint": [2, 3]}),
            json!({"footprint": [64, 1]}),
            json!({"pivot": [0, 0], "scale": 1.5, "footprint": [1, 1]}),
        ] {
            let mut fixture = Fixture::new(true, vec![with(sprite(), members.clone())]);
            fixture.format = format;
            let (_dir, _world, catalog, _) = loaded(&fixture).unwrap();
            let placement = catalog.placement("marker").unwrap();
            assert_eq!(
                placement.pivot.map(|p| json!(p)),
                members
                    .get("pivot")
                    .map(|p| json!([p[0].as_f64(), p[1].as_f64()]))
            );
            assert_eq!(placement.scale, members["scale"].as_f64());
            assert_eq!(
                placement.footprint.map(|f| json!(f)),
                members.get("footprint").cloned()
            );
        }
        let mut plain = Fixture::new(true, vec![sprite()]);
        plain.format = format;
        let (_dir, _world, catalog, _) = loaded(&plain).unwrap();
        assert_eq!(catalog.placement("marker"), Some(Placement::default()));
        assert_eq!(catalog.placement("absent"), None);
        assert!(!catalog.sets_footprints());
    }
    for (members, words) in [
        (json!({"pivot": [8]}), "pivot must be [x, y]"),
        (json!({"pivot": [8, 32, 0]}), "pivot must be [x, y]"),
        (json!({"pivot": ["8", 32]}), "pivot must be [x, y]"),
        (
            json!({"pivot": 8}),
            "prototype marker: pivot must be [x, y]",
        ),
        (
            json!({"footprint": 2}),
            "prototype marker: footprint must be [w, h]",
        ),
        (json!({"scale": 0.01}), "scale must be a number from 1/64"),
        (json!({"scale": 1e-50}), "scale must be a number from 1/64"),
        (json!({"pivot": [8193, 0]}), "pivot must be [x, y]"),
        (json!({"scale": 0}), "scale must be a number from 1/64"),
        (json!({"scale": -1}), "scale must be a number from 1/64"),
        (json!({"scale": 16.5}), "scale must be a number from 1/64"),
        (json!({"scale": "2"}), "scale must be a number from 1/64"),
        (json!({"scale": [2, 2]}), "scale must be a number from 1/64"),
        (json!({"footprint": [0, 1]}), "footprint must be [w, h]"),
        (json!({"footprint": [65, 1]}), "footprint must be [w, h]"),
        (json!({"footprint": [1.5, 1]}), "footprint must be [w, h]"),
        (json!({"footprint": [2]}), "footprint must be [w, h]"),
        (json!({"offset": [1, 2]}), "unknown or missing catalog key"),
        (json!({"size": "own"}), "unknown or missing catalog key"),
    ] {
        let fixture = Fixture::new(true, vec![with(sprite(), members.clone())]);
        let error = refusal(&fixture);
        assert!(error.contains(words), "{members}: {error}");
    }
}

#[test]
fn ground_entries_refuse_pivot_and_scale_and_isometric_ground_keeps_one_tile() {
    let ground = || proto("rug", (32, 16), BLUE, "ground");
    for (iso, members, words) in [
        (
            true,
            json!({"pivot": [16, 16]}),
            "prototype rug: pivot applies only to standing art",
        ),
        (
            false,
            json!({"pivot": [16, 16]}),
            "prototype rug: pivot applies only to standing art",
        ),
        (
            true,
            json!({"scale": 2}),
            "prototype rug: scale applies only to standing art",
        ),
        (
            false,
            json!({"scale": 1}),
            "prototype rug: scale applies only to standing art",
        ),
        (
            true,
            json!({"footprint": [2, 2]}),
            "prototype rug: isometric ground art covers exactly one tile, so its footprint must be [1, 1]",
        ),
        (
            true,
            json!({"footprint": [1, 2]}),
            "isometric ground art covers exactly one tile",
        ),
    ] {
        let fixture = Fixture::new(iso, vec![with(ground(), members.clone())]);
        let error = refusal(&fixture);
        assert!(error.contains(words), "{members}: {error}");
    }
    // [1, 1] is allowed in isometric views, any footprint top-down.
    let one = Fixture::new(true, vec![with(ground(), json!({"footprint": [1, 1]}))]);
    assert!(loaded(&one).is_ok());
    let rug = Fixture::new(false, vec![with(ground(), json!({"footprint": [2, 3]}))]).object(
        "rug_1",
        "rug",
        [1, 1],
        "item",
        0,
    );
    let p = prepared(&rug);
    // Top-down ground covers its footprint: 2 x 3 tiles.
    let [left, top, right, bottom] = rect(&p, "rug_1");
    assert_eq!((right - left, bottom - top), (64.0, 96.0));
}

/// The drawn rectangles of `members` and of the default placement for
/// 16 x 32 standing art on tile (1, 1).
fn placed(iso: bool, members: Value) -> ([f32; 4], [f32; 4], [u32; 4], [u32; 4]) {
    let draw = |members: Value| {
        // A one-tile view: no later ground draws over the art.
        let mut fixture = Fixture::new(
            iso,
            vec![with(proto("marker", (16, 32), RED, "standing"), members)],
        )
        .object("marker_1", "marker", [1, 1], "item", 0);
        fixture.bounds = [1, 1, 1, 1];
        let p = prepared(&fixture);
        (rect(&p, "marker_1"), painted(&frame(&p), RED).unwrap())
    };
    let (default, default_pixels) = draw(json!({}));
    let (moved, moved_pixels) = draw(members);
    (default, moved, default_pixels, moved_pixels)
}

#[test]
fn pivot_and_scale_place_art_at_the_expected_pixels() {
    for iso in [true, false] {
        // The default is the bottom centre: [8, 32] changes nothing.
        let (default, same, default_pixels, same_pixels) = placed(iso, json!({"pivot": [8, 32]}));
        assert_eq!(default, same);
        assert_eq!(default_pixels, same_pixels);
        // The foot: the default art's bottom centre.
        let foot = [f32::midpoint(default[0], default[2]), default[3]];
        // The pivot [4, 8] at scale 2: the art is 32 x 64 and its point
        // (4, 8) sits on the foot.
        let (_, moved, _, pixels) = placed(iso, json!({"pivot": [4, 8], "scale": 2}));
        assert_eq!(
            moved,
            [
                foot[0] - 8.0,
                foot[1] - 16.0,
                foot[0] + 24.0,
                foot[1] + 48.0
            ],
            "iso {iso}"
        );
        // The same in the rendered pixels.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let expected = moved.map(|v| v as u32);
        assert_eq!(pixels, expected, "iso {iso}");
        // Scale alone keeps the bottom centre on the foot.
        let (_, half, _, _) = placed(iso, json!({"scale": 0.5}));
        assert_eq!(
            half,
            [foot[0] - 4.0, foot[1] - 16.0, foot[0] + 4.0, foot[1]]
        );
        // A foot below the art hangs it above its tile.
        let (_, above, _, _) = placed(iso, json!({"pivot": [8, 40]}));
        assert_eq!(
            above,
            [default[0], default[1] - 8.0, default[2], default[3] - 8.0]
        );
    }
}

#[test]
fn a_two_by_two_footprint_sorts_and_picks_by_its_front_tile() {
    // Isometric diagonals: the 2 x 2 object's head (1, 1) is on diagonal
    // 2, its front tile (2, 2) on 4. A wide neighbour behind on (0, 3),
    // diagonal 3, and one in front on (3, 3), diagonal 6, overlap it.
    let build = |footprint: Value| {
        let mut fixture = Fixture::new(
            true,
            vec![
                with(proto("house", (64, 64), GOLD, "standing"), footprint),
                proto("post", (48, 64), RED, "standing"),
                proto("lamp", (16, 64), BLUE, "standing"),
            ],
        )
        .object("house_1", "house", [1, 1], "item", 0)
        .object("post_1", "post", [0, 3], "item", 0)
        .object("lamp_1", "lamp", [3, 3], "item", 0);
        fixture.bounds = [0, 0, 6, 6];
        prepared(&fixture)
    };
    let order = |p: &PreparedPreview, uid: &str| {
        let id = id_of(p, uid).unwrap();
        p.scene
            .quads()
            .iter()
            .find(|quad| quad.semantic_id == id)
            .unwrap()
            .painter_order
    };
    let overlap = |a: [f32; 4], b: [f32; 4]| {
        let x = f32::midpoint(a[0].max(b[0]), a[2].min(b[2]));
        let y = f32::midpoint(a[1].max(b[1]), a[3].min(b[3]));
        assert!(a[0].max(b[0]) < a[2].min(b[2]) && a[1].max(b[1]) < a[3].min(b[3]));
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        (x as u32, y as u32)
    };
    let one = build(json!({}));
    // As one tile on diagonal 2, the house draws under the post behind it.
    assert!(order(&one, "house_1") < order(&one, "post_1"));
    let two = build(json!({"footprint": [2, 2]}));
    assert!(order(&two, "post_1") < order(&two, "house_1"));
    assert!(order(&two, "house_1") < order(&two, "lamp_1"));
    // Its bottom centre is the front corner of tile (2, 2), one tile
    // lower than (1, 1)'s.
    let (a, b) = (rect(&one, "house_1"), rect(&two, "house_1"));
    assert_eq!([b[0] - a[0], b[1] - a[1]], [0.0, 16.0]);
    // Picks follow the drawn order where the art overlaps.
    let house = SelectionKey::Object {
        uid: "house_1".into(),
    };
    let (x, y) = overlap(rect(&two, "house_1"), rect(&two, "post_1"));
    assert_eq!(two.pick(1, x, y, false).unwrap(), Some(house.clone()));
    let (x, y) = overlap(rect(&one, "house_1"), rect(&one, "post_1"));
    assert_eq!(
        one.pick(1, x, y, false).unwrap(),
        Some(SelectionKey::Object {
            uid: "post_1".into()
        })
    );
    let (x, y) = overlap(rect(&two, "house_1"), rect(&two, "lamp_1"));
    assert_eq!(
        two.pick(1, x, y, false).unwrap(),
        Some(SelectionKey::Object {
            uid: "lamp_1".into()
        })
    );
    // The note no longer claims one-tile footprints.
    let note = |p: &PreparedPreview| {
        p.diagnostics
            .iter()
            .find(|d| d.code == "preview.effects-neutral")
            .unwrap()
            .message
            .clone()
    };
    assert_eq!(
        note(&one),
        "Preview v1 uses neutral effects and one-tile footprints; profile fields are retained without inferred rendering behavior."
    );
    assert_eq!(
        note(&two),
        "Preview v1 uses neutral effects; profile fields are retained without inferred rendering behavior."
    );
}

#[test]
fn objects_whose_head_lies_outside_the_view_draw_when_their_art_reaches_in() {
    // A 2 x 2 view. Tall art standing on (3, 3) reaches back two diagonals
    // into it; the same art on (6, 6), and short art on (2, 2), do not.
    // (On (5, 5) its top, lifted by the modelled half-pixel foot, is half a
    // pixel inside the view's far corner and counts, so the far test uses
    // (6, 6).)
    let mut fixture = Fixture::new(
        true,
        vec![
            proto("tower", (16, 64), RED, "standing"),
            proto("stone", (8, 8), BLUE, "standing"),
        ],
    )
    .object("tower_near", "tower", [3, 3], "item", 0)
    .object("tower_far", "tower", [6, 6], "item", 0)
    .object("stone_1", "stone", [2, 2], "item", 0)
    .object("stone_in", "stone", [1, 1], "item", 0);
    fixture.bounds = [0, 0, 2, 2];
    let p = prepared(&fixture);
    assert!(id_of(&p, "tower_near").is_some());
    assert!(id_of(&p, "tower_far").is_none());
    assert!(id_of(&p, "stone_1").is_none());
    assert!(id_of(&p, "stone_in").is_some());
    // Its top is drawn over the view's ground and picks it.
    let [left, top, right, _] = rect(&p, "tower_near");
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (x, y) = (f32::midpoint(left, right) as u32, (top + 4.0) as u32);
    assert_eq!(&frame(&p)[(y as usize * 320 + x as usize) * 4..][..4], &RED);
    assert_eq!(
        p.pick(1, x, y, false).unwrap(),
        Some(SelectionKey::Object {
            uid: "tower_near".into()
        })
    );
    // A footprint that reaches in from before the view draws too, top-down.
    let mut wide = Fixture::new(
        false,
        vec![with(
            proto("hall", (96, 96), GOLD, "standing"),
            json!({"footprint": [3, 3]}),
        )],
    )
    .object("hall_1", "hall", [2, 2], "item", 0);
    wide.bounds = [4, 4, 2, 2];
    assert!(id_of(&prepared(&wide), "hall_1").is_some());
    wide.bounds = [5, 5, 2, 2];
    assert!(id_of(&prepared(&wide), "hall_1").is_none());
    // Top-down, tall art reaches up the rows above it.
    let mut rows = Fixture::new(false, vec![proto("tower", (32, 96), RED, "standing")])
        .object("tower_1", "tower", [1, 4], "item", 0)
        .object("tower_2", "tower", [1, 5], "item", 0);
    rows.bounds = [0, 0, 3, 3];
    let p = prepared(&rows);
    assert!(id_of(&p, "tower_1").is_some());
    assert!(id_of(&p, "tower_2").is_none());
}

#[test]
fn ground_objects_with_a_z_draw_on_their_tile_with_one_warning() {
    let build = |z: i64| {
        let mut fixture = Fixture::new(true, vec![proto("rug", (32, 16), BLUE, "ground")])
            .object("rug_1", "rug", [1, 1], "floor", z)
            .object("rug_2", "rug", [2, 1], "floor", z);
        fixture.bounds = [0, 0, 3, 3];
        prepared(&fixture)
    };
    let flat = build(0);
    let lifted = build(5);
    assert_eq!(rect(&flat, "rug_1"), rect(&lifted, "rug_1"));
    assert_eq!(frame(&flat), frame(&lifted));
    assert!(
        flat.diagnostics
            .iter()
            .all(|d| d.code != "preview.ground-z-ignored")
    );
    let warning: Vec<_> = lifted
        .diagnostics
        .iter()
        .filter(|d| d.code == "preview.ground-z-ignored")
        .collect();
    assert_eq!(warning.len(), 1);
    assert_eq!(
        warning[0].message,
        "2 placed ground objects have a nonzero z; the preview draws ground art on its tile and ignores z."
    );
    // Standing art keeps its z.
    let tall =
        |z: i64| {
            let fixture = Fixture::new(true, vec![proto("marker", (16, 32), RED, "standing")])
                .object("marker_1", "marker", [1, 1], "item", z);
            rect(&prepared(&fixture), "marker_1")
        };
    assert_eq!(tall(0)[1] - tall(5)[1], 5.0);
}

#[test]
fn isometric_ground_draws_at_its_own_size_and_top_down_ground_fills_its_tile() {
    // 48 x 23 ground art on a 48 x 24 isometric tile is drawn 48 x 23,
    // not stretched to the diamond.
    let mut iso = Fixture::new(true, vec![proto("tile", (48, 23), BLUE, "ground")]).object(
        "tile_1",
        "tile",
        [1, 1],
        "floor",
        0,
    );
    iso.projection = json!({"kind":"isometric","tile_width":48,"tile_height":24});
    iso.protos[0].size = (48, 24);
    // One tile, so no neighbouring ground covers the art's corners.
    iso.bounds = [1, 1, 1, 1];
    let p = prepared(&iso);
    let [left, top, right, bottom] = rect(&p, "tile_1");
    assert_eq!((right - left, bottom - top), (48.0, 23.0));
    let pixels = painted(&frame(&p), BLUE).unwrap();
    assert_eq!((pixels[2] - pixels[0], pixels[3] - pixels[1]), (48, 23));
    // Top-down ground is stretched to its tile.
    let top_down = Fixture::new(false, vec![proto("tile", (20, 20), BLUE, "ground")]).object(
        "tile_1",
        "tile",
        [1, 1],
        "floor",
        0,
    );
    let p = prepared(&top_down);
    let [left, top, right, bottom] = rect(&p, "tile_1");
    assert_eq!((right - left, bottom - top), (32.0, 32.0));
}

/// The pixel and the pick at the middle of `uid`'s art, `up` pixels above
/// its bottom.
fn seen(p: &PreparedPreview, uid: &str, up: f32) -> ([u8; 4], Option<SelectionKey>) {
    let [left, _, right, bottom] = rect(p, uid);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (x, y) = (f32::midpoint(left, right) as u32, (bottom - up) as u32);
    let pixels = frame(p);
    let at = (y as usize * 320 + x as usize) * 4;
    (
        pixels[at..at + 4].try_into().unwrap(),
        p.pick(1, x, y, false).unwrap(),
    )
}

#[test]
fn render_layers_before_the_ground_layers_are_accepted_and_draw_over_the_ground() {
    // The World FORMAT example orders a system layer before the ground.
    // The renderer is given the ground layers first, so a standing object
    // on `sys` still draws over its floor and is picked (ADR 0021).
    for iso in [true, false] {
        let mut fixture = Fixture::new(iso, vec![proto("marker", (16, 32), RED, "standing")])
            .object("marker_1", "marker", [1, 1], "item", 0)
            .object("marker_0", "marker", [2, 1], "sys", 0);
        fixture.render_layers = vec!["sys", "floor", "item"];
        let p = prepared(&fixture);
        assert!(painted(&frame(&p), GRASS).is_some());
        let marker = SelectionKey::Object {
            uid: "marker_0".into(),
        };
        assert_eq!(seen(&p, "marker_0", 4.0), (RED, Some(marker)), "iso {iso}");
    }
}

#[test]
fn a_layer_between_ground_layers_keeps_standing_depth() {
    // Top-down, render layers floor, rock, mask, tree with floor and mask
    // the ground: a rock on row 2 stands in front of a tree on row 1, so
    // its top, which reaches into row 1, draws over the tree and picks.
    let mut fixture = Fixture::new(
        false,
        vec![
            proto("rock", (32, 48), RED, "standing"),
            proto("tree", (32, 64), BLUE, "standing"),
        ],
    )
    .object("rock_1", "rock", [1, 2], "rock", 0)
    .object("tree_1", "tree", [1, 1], "tree", 0);
    fixture.render_layers = vec!["floor", "rock", "mask", "tree"];
    fixture.ground_layers = vec!["floor", "mask"];
    let p = prepared(&fixture);
    let rock = SelectionKey::Object {
        uid: "rock_1".into(),
    };
    assert_eq!(seen(&p, "rock_1", 40.0), (RED, Some(rock)));
}

#[test]
fn isometric_standing_art_is_not_cut_by_flat_ground_in_front_of_it() {
    // Renderer 0.9.0 draws flat isometric ground first (ADR 0021). Art
    // 64 px wide on (1, 1) overlaps the diamonds of (2, 1) and (1, 2),
    // whose ground comes on a later diagonal; under 0.8.0 that ground
    // painted over the art's lower corners.
    let fixture = Fixture::new(true, vec![proto("wall", (64, 32), RED, "standing")]).object(
        "wall_1",
        "wall",
        [1, 1],
        "item",
        0,
    );
    let p = prepared(&fixture);
    let [left, top, right, bottom] = rect(&p, "wall_1");
    let pixels = frame(&p);
    // Every pixel of the art's rectangle is the art's.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    for y in (top as u32)..(bottom as u32) {
        for x in (left as u32)..(right as u32) {
            let at = (y as usize * 320 + x as usize) * 4;
            assert_eq!(&pixels[at..at + 4], &RED, "({x}, {y})");
        }
    }
    assert_eq!(
        painted(&pixels, RED).unwrap(),
        rect(&p, "wall_1").map(|v| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let v = v as u32;
            v
        })
    );
}

/// A chunk `height` grid with `height(x, y)` at each tile.
fn heights(height: impl Fn(i64, i64) -> i64) -> Value {
    let rows: Vec<Value> = (0..32)
        .map(|y| Value::from((0..32).map(|x| height(x, y)).collect::<Vec<_>>()))
        .collect();
    json!({ "rows": rows })
}
fn quads_of(p: &PreparedPreview, uid: &str) -> usize {
    let id = id_of(p, uid).unwrap();
    p.scene
        .quads()
        .iter()
        .filter(|quad| quad.semantic_id == id)
        .count()
}

#[test]
fn ground_objects_draw_only_on_the_height_field() {
    // Heights of 40 on a stacked layer (layer 1, 8 units a layer). The
    // height field is the 3 x 3 view and one tile around it: ground on the
    // ring tile (3, 3) draws flat at its height, as on (2, 2) inside the
    // view one diagonal step behind; on (4, 4) and (5, 5), beyond the
    // field, it is not drawn, though its tall art would reach in.
    let mut fixture = Fixture::new(true, vec![proto("pillar", (32, 64), BLUE, "ground")])
        .object("pillar_in", "pillar", [2, 2], "floor", 0)
        .object("pillar_ring", "pillar", [3, 3], "floor", 0)
        .object("pillar_out", "pillar", [4, 4], "floor", 0)
        .object("pillar_far", "pillar", [5, 5], "floor", 0);
    fixture.bounds = [0, 0, 3, 3];
    fixture.height = json!({"fill": 40});
    fixture.layer = 1;
    fixture.layer_height = Some(8);
    let p = prepared(&fixture);
    let inside = rect(&p, "pillar_in");
    let ring = rect(&p, "pillar_ring");
    assert_eq!(
        ring,
        [inside[0], inside[1] + 16.0, inside[2], inside[3] + 16.0]
    );
    assert_eq!(quads_of(&p, "pillar_ring"), 1);
    assert!(id_of(&p, "pillar_out").is_none());
    assert!(id_of(&p, "pillar_far").is_none());
}

#[test]
fn standing_art_from_beyond_the_height_field_keeps_its_height() {
    // The same art on (1, 1) and on (5, 5), four diagonal steps (64 px)
    // in front, beyond the height field, on ground of height 40 on a
    // stacked layer: both stand at their tile's elevation.
    let mut fixture = Fixture::new(true, vec![proto("tower", (16, 160), RED, "standing")])
        .object("tower_in", "tower", [1, 1], "item", 3)
        .object("tower_out", "tower", [5, 5], "item", 3);
    fixture.bounds = [0, 0, 3, 3];
    fixture.height = json!({"fill": 40});
    fixture.layer = 1;
    fixture.layer_height = Some(8);
    let p = prepared(&fixture);
    let inside = rect(&p, "tower_in");
    let outside = rect(&p, "tower_out");
    assert_eq!(
        outside,
        [inside[0], inside[1] + 64.0, inside[2], inside[3] + 64.0]
    );
}

#[test]
fn a_tile_height_or_a_z_lifts_art_into_the_view() {
    // 16 x 16 art on (4, 4) stands 62.5 px down from the view's far
    // corner's 48: raised 40 by its tile's height or its z it reaches in.
    let build = |height: i64, z: i64| {
        let mut fixture = Fixture::new(true, vec![proto("stone", (16, 16), RED, "standing")])
            .object("stone_1", "stone", [4, 4], "item", z);
        fixture.bounds = [0, 0, 3, 3];
        fixture.height = heights(|x, y| if (x, y) == (4, 4) { height } else { 0 });
        id_of(&prepared(&fixture), "stone_1").is_some()
    };
    assert!(!build(0, 0));
    assert!(build(40, 0));
    assert!(build(0, 40));
    // The view's own height counts too: the view sunk by 40 reaches the
    // art on its flat tile.
    let mut sunk = Fixture::new(true, vec![proto("stone", (16, 16), RED, "standing")]).object(
        "stone_1",
        "stone",
        [4, 4],
        "item",
        0,
    );
    sunk.bounds = [0, 0, 3, 3];
    sunk.height = heights(|x, y| if x < 3 && y < 3 { -40 } else { 0 });
    assert!(id_of(&prepared(&sunk), "stone_1").is_some());
}

#[test]
fn the_scan_reaches_as_far_as_pivot_scale_and_lift_put_art() {
    // Top-down: art hung 320 px above its foot by its pivot, scaled 12
    // times, or lifted 320 by its z, reaches the 3 x 3 view from row 12.
    let build = |members: Value, z: i64| {
        let mut fixture = Fixture::new(
            false,
            vec![with(proto("kite", (32, 32), RED, "standing"), members)],
        )
        .object("kite_1", "kite", [1, 12], "item", z);
        fixture.bounds = [0, 0, 3, 3];
        id_of(&prepared(&fixture), "kite_1").is_some()
    };
    assert!(!build(json!({}), 0));
    assert!(build(json!({"pivot": [16, 352]}), 0));
    assert!(build(json!({"scale": 12}), 0));
    assert!(build(json!({}), 320));
}

#[test]
fn broken_art_keeps_its_entry_s_footprint() {
    // A 3 x 3 footprint on (-2, -2) covers the view's first tile; its art
    // is broken, so placeholder art draws, still with that footprint.
    let mut fixture = Fixture::new(
        false,
        vec![with(
            proto("hall", (32, 32), GOLD, "standing"),
            json!({"footprint": [3, 3]}),
        )],
    );
    fixture
        .objects
        .push(json!({"uid":"hall_1","at":[30,30],"proto":"hall","layer":"item"}));
    fixture.bounds = [32, 32, 3, 3];
    // The object lies in chunk (0, 0) at (30, 30): its footprint covers
    // (30..33, 30..33), the view's tile (32, 32).
    let (_dir, _world, _catalog, p) = loaded_with(&fixture, PreviewLimits::default(), |root| {
        let path = root.join("preview-assets/hall.atx1");
        let mut bytes = fs::read(&path).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(path, bytes).unwrap();
    })
    .unwrap();
    assert!(id_of(&p, "hall_1").is_some());
    assert!(p.diagnostics.iter().any(|d| d.code == "preview.broken-art"));
}

#[test]
fn the_object_budget_counts_what_a_view_draws() {
    // A full chunk of small art and a one-tile view: the view draws a
    // handful of objects, far under a budget of 16, though the scan visits
    // every object of the chunk.
    let mut fixture = Fixture::new(true, vec![proto("stone", (8, 8), RED, "standing")]);
    for y in 0..32 {
        for x in 0..32 {
            fixture.objects.push(
                json!({"uid":format!("stone_{x}_{y}"),"at":[x,y],"proto":"stone","layer":"item"}),
            );
        }
    }
    fixture.bounds = [10, 10, 1, 1];
    let limits = PreviewLimits {
        maximum_objects: 16,
        ..PreviewLimits::default()
    };
    let (_dir, _world, _catalog, p) = loaded_with(&fixture, limits, |_| {}).unwrap();
    assert!(id_of(&p, "stone_10_10").is_some());
    assert!(p.picks.len() < 16, "{}", p.picks.len());
}

#[test]
fn a_scale_that_passes_the_renderer_s_span_is_refused_at_load() {
    // 600 px art: at scale 13 it is 7,800 pixels, under the renderer's
    // 8,191; at 14, 8,400, and every view drawing it would fail.
    let banner = |scale: f64| {
        Fixture::new(
            true,
            vec![with(
                proto("banner", (600, 4), RED, "standing"),
                json!({ "scale": scale }),
            )],
        )
    };
    assert!(loaded(&banner(13.0)).is_ok());
    let error = refusal(&banner(14.0));
    assert!(
        error.contains("prototype banner: at scale 14 its art is 8400 pixels a side, over the renderer's limit of 8191 pixels"),
        "{error}"
    );
}

#[test]
fn every_standing_entry_stays_within_the_renderer_s_span() {
    // Unscaled art 8,191 pixels a side loads; 8,192 does not.
    let side = |width: u32, members: Value| {
        Fixture::new(
            true,
            vec![with(proto("strip", (width, 1), RED, "standing"), members)],
        )
    };
    assert!(loaded(&side(8191, json!({}))).is_ok());
    let error = refusal(&side(8192, json!({})));
    assert!(
        error.contains("prototype strip: at scale 1 its art is 8192 pixels a side"),
        "{error}"
    );
    // The renderer scales by the f32 it is given: a scale a hair above 1
    // in f64 is exactly 1 as f32, and fits.
    assert!(loaded(&side(8191, json!({"scale": 1.000_000_01}))).is_ok());
}

/// Whether `fixture`'s catalog loads, without preparing a view.
fn catalog_loads(fixture: &Fixture) -> Result<(), String> {
    let (_dir, root, world, _) = fixture.write();
    loader::load(&root, &world, PreviewLimits::default())
        .map(|_| ())
        .map_err(|e| e.0)
}

#[test]
fn ground_art_stays_within_the_renderer_s_span() {
    // Isometric flat ground is drawn at its art's own size.
    let iso =
        |width: u32| Fixture::new(true, vec![proto("floor_strip", (width, 1), BLUE, "ground")]);
    assert!(catalog_loads(&iso(8191)).is_ok());
    let error = catalog_loads(&iso(8192)).unwrap_err();
    assert!(
        error.contains("prototype floor_strip: as ground its art is 8192 pixels a side"),
        "{error}"
    );
    // Top-down ground is drawn across its footprint's tiles, whatever its
    // art's size: two tiles of 4,095 fit, two of 4,096 do not.
    let top = |tile: u32| {
        let mut fixture = Fixture::new(
            false,
            vec![with(
                proto("rug", (4, 4), BLUE, "ground"),
                json!({"footprint": [2, 1]}),
            )],
        );
        fixture.projection = json!({"kind": "top_down", "tile_size": tile});
        fixture
    };
    assert!(catalog_loads(&top(4095)).is_ok());
    let error = catalog_loads(&top(4096)).unwrap_err();
    assert!(
        error.contains("prototype rug: as ground its footprint's tiles are 8192 pixels a side"),
        "{error}"
    );
}

/// The top-down 3 x 3 view at the origin with 32 x 32 standing art on
/// (1, `row`) at `z`, over `height`: whether it is drawn.
fn far_kite(row: i64, z: i64, height: Value) -> bool {
    let mut fixture = Fixture::new(false, vec![proto("kite", (32, 32), RED, "standing")]).object(
        "kite_1",
        "kite",
        [1, row],
        "item",
        z,
    );
    fixture.bounds = [0, 0, 3, 3];
    fixture.height = height;
    id_of(&prepared(&fixture), "kite_1").is_some()
}

#[test]
fn the_scan_reaches_as_far_as_heights_of_either_sign_can_lift_art() {
    // The view sunk to -320 lifts art standing at 0 on row 12 320 px
    // (ten rows) against it: the scan must count the heights' size.
    assert!(!far_kite(12, 0, json!({"fill": 0})));
    assert!(far_kite(
        12,
        0,
        heights(|_, y| if y < 3 { -320 } else { 0 })
    ));
    // A +160 object against a -160 view: 320 px, from twice the largest
    // height.
    assert!(far_kite(
        12,
        0,
        heights(|x, y| {
            if y < 3 {
                -160
            } else if (x, y) == (1, 12) {
                160
            } else {
                0
            }
        })
    ));
}

#[test]
fn the_scan_reaches_as_far_as_a_negative_z_can_lower_art() {
    // Art on (2, 7) lowered 400 px by its z reaches the view on rows 20 to
    // 22 from thirteen rows above.
    let build = |z: i64| {
        let mut fixture = Fixture::new(false, vec![proto("kite", (32, 32), RED, "standing")])
            .object("kite_1", "kite", [2, 7], "item", z);
        fixture.bounds = [1, 20, 3, 3];
        id_of(&prepared(&fixture), "kite_1").is_some()
    };
    assert!(!build(0));
    assert!(build(-400));
}

#[test]
fn ring_ground_rises_with_its_tile_into_the_view() {
    // Small ground art on the ring tile (3, 3), just in front of the view's
    // far corner: raised 20 by its tile it reaches in.
    let build =
        |height: i64| {
            let mut fixture = Fixture::new(true, vec![proto("plate", (8, 2), BLUE, "ground")])
                .object("plate_1", "plate", [3, 3], "floor", 0);
            fixture.bounds = [0, 0, 3, 3];
            fixture.height = heights(|x, y| if (x, y) == (3, 3) { height } else { 0 });
            id_of(&prepared(&fixture), "plate_1").is_some()
        };
    assert!(!build(0));
    assert!(build(20));
}

#[test]
fn the_lift_is_read_again_for_each_world_revision() {
    // World A has nothing far away; world B adds art on (1, 13) lifted 330
    // by its z into the view. One loaded catalog and its art serve both,
    // A, B, A, B, as an edit, an undo and a redo would.
    let mut fixture = Fixture::new(false, vec![proto("kite", (32, 32), RED, "standing")]);
    fixture.bounds = [0, 0, 3, 3];
    let (dir, root, world_a, _) = fixture.write();
    let limits = PreviewLimits::default();
    let (catalog, cache) = loader::load(&root, &world_a, limits).unwrap();
    let chunk = dir.path().join("planes/main/layers/0/0_0.jsonc");
    let a_text = fs::read_to_string(&chunk).unwrap();
    let mut b: Value = serde_json::from_str(&a_text).unwrap();
    b["objects"]
        .as_array_mut()
        .unwrap()
        .push(json!({"uid":"kite_1","at":[1,13],"proto":"kite","layer":"item","z":330}));
    fs::write(&chunk, b.to_string()).unwrap();
    let world_b = tilewright_source::load(dir.path()).unwrap();
    fs::write(&chunk, &a_text).unwrap();
    let view = catalog.default_view(&world_a, 320, 240, 1);
    for (world, drawn) in [
        (&world_a, false),
        (&world_b, true),
        (&world_a, false),
        (&world_b, true),
    ] {
        let p = prepare(world, &catalog, &cache, &view, limits).unwrap();
        assert_eq!(id_of(&p, "kite_1").is_some(), drawn);
    }
}

#[test]
fn top_down_ground_footprints_reaching_the_view_s_first_tiles_draw() {
    // Top-down, a 4 x 4 rug whose head lies three tiles before the view
    // still covers its first tiles: the height field reaches it.
    let mut fixture = Fixture::new(
        false,
        vec![with(
            proto("rug", (32, 32), BLUE, "ground"),
            json!({"footprint": [4, 4]}),
        )],
    )
    .object("rug_1", "rug", [7, 7], "floor", 0)
    .object("rug_2", "rug", [6, 6], "floor", 0);
    fixture.bounds = [10, 10, 3, 3];
    let p = prepared(&fixture);
    assert!(id_of(&p, "rug_1").is_some());
    // One tile further, its footprint misses the view.
    assert!(id_of(&p, "rug_2").is_none());
}

#[test]
fn a_neighbouring_chunk_s_z_widens_the_scan() {
    // Art on (1, 40), in chunk (0, 1), lifted 1,200 px by its z, reaches
    // the 3 x 3 view at the origin from 38 rows below: the lift is read
    // from every chunk within the scan's reach, not only the view's.
    let mut fixture = Fixture::new(false, vec![proto("kite", (32, 32), RED, "standing")]);
    fixture.bounds = [0, 0, 3, 3];
    let (_dir, _world, _catalog, p) = loaded_with(&fixture, PreviewLimits::default(), |root| {
        put(
            root,
            "planes/main/layers/0/0_1.jsonc",
            &json!({"format":"tilewright.chunk/1","plane":"main","layer":0,"chunk":[0,1],
                "objects":[{"uid":"kite_1","at":[1,8],"proto":"kite","layer":"item","z":1200}]})
            .to_string(),
        );
    })
    .unwrap();
    assert!(id_of(&p, "kite_1").is_some());
}

#[test]
fn the_lift_follows_the_view_across_chunk_windows() {
    // One loaded catalog and art. View A at the origin has nothing to lift
    // within 256 tiles; view B, 320 tiles to the right, has art on
    // (321, 40) lifted 1,200 px into it. A, B, A, B: the lift is read for
    // each window, so B draws the art each time.
    let mut fixture = Fixture::new(false, vec![proto("kite", (32, 32), RED, "standing")]);
    fixture.bounds = [0, 0, 3, 3];
    let (dir, _, _, _) = fixture.write();
    put(
        dir.path(),
        "planes/main/layers/0/10_1.jsonc",
        &json!({"format":"tilewright.chunk/1","plane":"main","layer":0,"chunk":[10,1],
            "objects":[{"uid":"kite_1","at":[1,8],"proto":"kite","layer":"item","z":1200}]})
        .to_string(),
    );
    let root = SourceRoot::new(dir.path());
    let world = tilewright_source::load(dir.path()).unwrap();
    let limits = PreviewLimits::default();
    let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
    let at = |bounds: [i64; 4]| {
        let mut view = catalog.default_view(&world, 320, 240, 1);
        view.bounds = bounds;
        #[allow(clippy::cast_precision_loss)]
        {
            view.camera.center = [bounds[0] as f64 + 1.5, bounds[1] as f64 + 1.5];
        }
        view
    };
    for (bounds, drawn) in [
        ([0, 0, 3, 3], false),
        ([320, 0, 3, 3], true),
        ([0, 0, 3, 3], false),
        ([320, 0, 3, 3], true),
    ] {
        let p = prepare(&world, &catalog, &cache, &at(bounds), limits).unwrap();
        assert_eq!(id_of(&p, "kite_1").is_some(), drawn, "{bounds:?}");
    }
}
