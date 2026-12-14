// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Facings and view rotation (ADR 0022): a prototype's `facing` member,
//! read strictly; the art an object draws with for its facing, as the
//! view shows it; the default art and its finding; and a view turned by
//! quarter turns, which turns the plane before the shared renderer
//! projects it, so picking, culling, footprints, heights and draw order
//! all follow.
// Placement is exact: positions are whole or half pixels.
#![allow(clippy::float_cmp)]

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fmt::Write, fs, path::Path};
use tilewright_editor_preview::{
    PreparedPreview, PreviewCatalog, PreviewLimits, SelectionKey, ViewSpec, loader, prepare,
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
const GREY: [u8; 4] = [128, 128, 128, 255];
const NORTH: [u8; 4] = [220, 30, 40, 255];
const EAST: [u8; 4] = [30, 40, 220, 255];
const SOUTH: [u8; 4] = [230, 180, 20, 255];
const TALL: [u8; 4] = [200, 40, 200, 255];
const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;

/// A resource of the test world: id, size and colour.
struct Art(&'static str, (u32, u32), [u8; 4]);

/// The test world: an isometric 32 × 16 plane `main`, ground layer
/// `floor` of `grass` and render layer `item`, the object field `facing`
/// (`n`, `e`, `s`, `w`) and `label`, and the `chair` prototype drawn with
/// `chair` (grey) by default and the facing art `chair_n` (red), `chair_e`
/// (blue) and `chair_s` (gold); `w` has no art.
struct Fixture {
    arts: Vec<Art>,
    prototypes: Vec<Value>,
    objects: Vec<Value>,
    bounds: [i64; 4],
    height: Value,
    format: &'static str,
    projection: Value,
}

#[allow(clippy::needless_pass_by_value)]
fn chair(facing: Value) -> Value {
    json!({"proto": "chair", "resource": "chair", "anchor": "standing", "facing": facing})
}
fn facing() -> Value {
    json!({"field": "facing", "resources": {"n": "chair_n", "e": "chair_e", "s": "chair_s"},
        "order": ["n", "e", "s", "w"]})
}

impl Fixture {
    fn new(chair_entry: Value) -> Self {
        Self {
            arts: vec![
                Art("grass", (32, 16), GRASS),
                Art("chair", (16, 32), GREY),
                Art("chair_n", (16, 32), NORTH),
                Art("chair_e", (16, 32), EAST),
                Art("chair_s", (16, 32), SOUTH),
                Art("tower", (16, 128), TALL),
            ],
            prototypes: vec![
                json!({"proto": "grass", "resource": "grass", "anchor": "ground"}),
                json!({"proto": "tower", "resource": "tower", "anchor": "standing"}),
                chair_entry,
            ],
            objects: Vec::new(),
            bounds: [4, 4, 4, 4],
            height: json!({"fill": 0}),
            format: "tilewright.editor-preview/1",
            projection: json!({"kind": "isometric", "tile_width": 32, "tile_height": 16}),
        }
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
        put(
            root,
            "world.jsonc",
            r#"{"format":"tilewright.world/1","profile":"profile/profile.jsonc","planes":["main"]}"#,
        );
        put(
            root,
            "profile/profile.jsonc",
            &json!({"format":"tilewright.profile/1","id":"facings.test","version":"1",
                "projection":self.projection,"render_layers":["floor","item"],
                "ground_layers":["floor"],"definition_types":{"proto":{"schema":"schema/empty.jsonc"}},
                "object_fields":"schema/object.jsonc","zone_properties":"schema/empty.jsonc"})
            .to_string(),
        );
        put(
            root,
            "profile/schema/empty.jsonc",
            r#"{"format":"tilewright.schema/1","fields":{}}"#,
        );
        put(
            root,
            "profile/schema/object.jsonc",
            &json!({"format": "tilewright.schema/1", "fields": {
                "facing": {"type": "string", "values": ["n", "e", "s", "w"]},
                "label": {"type": "string", "max_length": 8},
                "count": {"type": "integer", "min": 0, "max": 9}
            }})
            .to_string(),
        );
        put(
            root,
            "planes/main/plane.jsonc",
            r#"{"format":"tilewright.plane/1","id":"main","kind":"shared","chunk_size":32}"#,
        );
        let chunk = json!({"format":"tilewright.chunk/1","plane":"main","layer":0,"chunk":[0,0],
            "terrain":{"floor":{"palette":{"g":"grass"},"fill":"g"},"height":self.height},
            "objects":self.objects});
        put(root, "planes/main/layers/0/0_0.jsonc", &chunk.to_string());
        let mut resources = Vec::new();
        for Art(id, size, color) in &self.arts {
            let bytes = atx(size.0, size.1, *color);
            let path = format!("preview-assets/{id}.atx1");
            put(root, &path, "");
            fs::write(root.join(&path), &bytes).unwrap();
            resources.push(
                json!({"id":id,"path":path,"sha256":digest(&bytes),"width":size.0,
                "height":size.1,"license":"MIT","author":"Seraphina Studios",
                "notice":"authored deterministic geometric fixture"}),
            );
        }
        let protos: Vec<String> = self
            .prototypes
            .iter()
            .map(|entry| entry["proto"].as_str().unwrap().to_owned())
            .collect();
        for proto in &protos {
            put(
                root,
                &format!("defs/proto/{proto}.jsonc"),
                &json!({"format":"tilewright.def/1","type":"proto","id":proto,"fields":{}})
                    .to_string(),
            );
        }
        let catalog = json!({"format":self.format,"profile":{"id":"facings.test","version":"1"},
            "view":{"plane":"main","layer":0,"bounds":self.bounds},"presentation":"schematic",
            "resources":resources,"prototypes":self.prototypes,
            "editing":{"movable_uids":[],"terrain":[],"fields":[]}});
        put(root, "preview.jsonc", &catalog.to_string());
        dir
    }
}

struct Loaded {
    _dir: tempfile::TempDir,
    world: World,
    catalog: PreviewCatalog,
    cache: tilewright_editor_preview::ReadyResources,
}
fn load(fixture: &Fixture) -> Result<Loaded, String> {
    let dir = fixture.write();
    let root = SourceRoot::new(dir.path());
    let world = tilewright_source::load(dir.path()).map_err(|e| format!("{e:?}"))?;
    let (catalog, cache) =
        loader::load(&root, &world, PreviewLimits::default()).map_err(|e| e.0)?;
    Ok(Loaded {
        _dir: dir,
        world,
        catalog,
        cache,
    })
}
impl Loaded {
    fn view(&self, rotation: u8) -> ViewSpec {
        let mut view = self.catalog.default_view(&self.world, WIDTH, HEIGHT, 1);
        view.rotation = rotation;
        view
    }
    fn prepared(&self, rotation: u8) -> PreparedPreview {
        self.prepared_view(&self.view(rotation))
    }
    fn prepared_view(&self, view: &ViewSpec) -> PreparedPreview {
        prepare(
            &self.world,
            &self.catalog,
            &self.cache,
            view,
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

fn id_of(prepared: &PreparedPreview, uid: &str) -> Option<SemanticId> {
    prepared
        .picks
        .iter()
        .find(|(_, key)| **key == SelectionKey::Object { uid: uid.into() })
        .map(|(id, _)| *id)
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
/// The colour drawn at the middle of `uid`'s art.
fn color_of(prepared: &PreparedPreview, uid: &str) -> [u8; 4] {
    let [left, top, right, bottom] = rect(prepared, uid);
    let pixels = frame(prepared);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (x, y) = (
        f32::midpoint(left, right) as usize,
        f32::midpoint(top, bottom) as usize,
    );
    let at = (y * WIDTH as usize + x) * 4;
    pixels[at..at + 4].try_into().unwrap()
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
fn codes(prepared: &PreparedPreview) -> Vec<&'static str> {
    prepared.diagnostics.iter().map(|d| d.code).collect()
}
fn finding<'a>(prepared: &'a PreparedPreview, code: &str) -> Option<&'a str> {
    prepared
        .diagnostics
        .iter()
        .find(|d| d.code == code)
        .map(|d| d.message.as_str())
}

/// Where the plane point `point` lands on screen in `view` turned
/// `rotation` quarter turns, by the 32 × 16 projection centred on the
/// camera: the point's offset from the centre turned, then projected.
fn screen(view: &ViewSpec, point: [f64; 2], rotation: u8) -> [f64; 2] {
    let mut d = [
        point[0] - view.camera.center[0],
        point[1] - view.camera.center[1],
    ];
    for _ in 0..rotation {
        d = [-d[1], d[0]];
    }
    [
        (d[0] - d[1]) * 16.0 + f64::from(WIDTH) / 2.0,
        (d[0] + d[1]) * 8.0 + f64::from(HEIGHT) / 2.0,
    ]
}

#[test]
fn the_facing_member_reads_strictly() {
    // Accepted in both formats, with or without `order`.
    let loaded = load(&Fixture::new(chair(facing()))).unwrap();
    let member = loaded.catalog.facing("chair").unwrap();
    assert_eq!(member.field, "facing");
    assert_eq!(member.resources["e"], "chair_e");
    assert_eq!(member.order, ["n", "e", "s", "w"]);
    assert!(member.turns_with_view());
    assert!(loaded.catalog.facing("tower").is_none());
    assert!(loaded.catalog.sets_facings());
    let mut second = Fixture::new(chair(
        json!({"field": "facing", "resources": {"n": "chair_n", "s": "chair_s"}}),
    ));
    second.format = "tilewright.editor-preview/2";
    let unordered = load(&second).unwrap();
    let member = unordered.catalog.facing("chair").unwrap();
    assert!(member.order.is_empty());
    assert!(!member.turns_with_view());
    assert_eq!(member.cycle(), ["n", "s"]);

    // Each refusal names the prototype.
    for (bad, words) in [
        (json!("facing"), "must be an object"),
        (
            json!({"field": "facing", "resources": {"n": "chair_n"}, "extra": 1}),
            "must be an object",
        ),
        (json!({"resources": {"n": "chair_n"}}), "must be an object"),
        (
            json!({"field": "label", "resources": {"n": "chair_n"}}),
            "of type string with values",
        ),
        (
            json!({"field": "count", "resources": {"n": "chair_n"}}),
            "of type string with values",
        ),
        (
            json!({"field": "nothing", "resources": {"n": "chair_n"}}),
            "of type string with values",
        ),
        (
            json!({"field": "facing", "resources": {}}),
            "resources must map 1 to 64",
        ),
        (
            json!({"field": "facing", "resources": {"up": "chair_n"}}),
            "resources keys must be values",
        ),
        (
            json!({"field": "facing", "resources": {"n": "missing"}}),
            "must name catalog resources",
        ),
        (
            json!({"field": "facing", "resources": {"n": 3}}),
            "must name catalog resources",
        ),
        (
            json!({"field": "facing", "resources": {"n": "chair_n"}, "order": ["n"]}),
            "order must list 2 to 64",
        ),
        (
            json!({"field": "facing", "resources": {"n": "chair_n"}, "order": ["n", "n"]}),
            "order lists a value twice",
        ),
        (
            json!({"field": "facing", "resources": {"n": "chair_n"}, "order": ["n", "up"]}),
            "order must be values",
        ),
    ] {
        let error = refusal(&Fixture::new(chair(bad.clone())));
        assert!(
            error.contains("prototype chair: facing") && error.contains(words),
            "{bad}: {error}"
        );
    }
}

#[test]
fn an_object_draws_the_art_of_its_facing_as_the_view_shows_it() {
    let fixture = Fixture::new(chair(facing()))
        .object("north", "chair", [5, 5], Some("n"))
        .object("east", "chair", [6, 5], Some("e"));
    let loaded = load(&fixture).unwrap();
    // The view turns the World clockwise, so each object shows the art of
    // the facing a quarter further clockwise per turn; `w` has none.
    let expected = [(NORTH, EAST), (EAST, SOUTH), (SOUTH, GREY), (GREY, NORTH)];
    for (rotation, (north, east)) in (0..4).zip(expected) {
        let prepared = loaded.prepared(rotation);
        assert_eq!(color_of(&prepared, "north"), north, "turn {rotation}");
        assert_eq!(color_of(&prepared, "east"), east, "turn {rotation}");
        let defaulted = usize::from(north == GREY) + usize::from(east == GREY);
        assert_eq!(
            codes(&prepared).contains(&"preview.facing-default"),
            defaulted > 0,
            "turn {rotation}"
        );
    }
}

#[test]
fn facings_that_do_not_turn_with_the_view_draw_as_stored() {
    // Three values: no quarter turn is a whole number of steps.
    let fixture = Fixture::new(chair(json!({"field": "facing",
        "resources": {"n": "chair_n", "e": "chair_e", "s": "chair_s"}, "order": ["n", "e", "s"]})))
    .object("east", "chair", [5, 5], Some("e"));
    let loaded = load(&fixture).unwrap();
    for rotation in 0..4 {
        assert_eq!(color_of(&loaded.prepared(rotation), "east"), EAST);
    }
}

#[test]
fn missing_art_for_a_facing_draws_the_default_with_one_finding() {
    let fixture = Fixture::new(chair(facing()))
        .object("west", "chair", [5, 5], Some("w"))
        .object("unset", "chair", [6, 6], None)
        .object("north", "chair", [7, 5], Some("n"))
        .object("tower", "tower", [5, 7], None);
    let loaded = load(&fixture).unwrap();
    let prepared = loaded.prepared(0);
    assert_eq!(color_of(&prepared, "west"), GREY);
    assert_eq!(color_of(&prepared, "unset"), GREY);
    assert_eq!(color_of(&prepared, "north"), NORTH);
    assert_eq!(
        prepared
            .diagnostics
            .iter()
            .filter(|d| d.code == "preview.facing-default")
            .count(),
        1
    );
    assert_eq!(
        finding(&prepared, "preview.facing-default").unwrap(),
        "2 placed objects have no art for their facing as shown; the preview draws their prototype's default art."
    );
    // A prototype without the member is never counted.
    let plain = load(&Fixture::new(chair(facing())).object("tower", "tower", [5, 5], None))
        .unwrap()
        .prepared(0);
    assert!(finding(&plain, "preview.facing-default").is_none());
    let one = load(&Fixture::new(chair(facing())).object("west", "chair", [5, 5], Some("w")))
        .unwrap()
        .prepared(0);
    assert_eq!(
        finding(&one, "preview.facing-default").unwrap(),
        "1 placed object has no art for its facing as shown; the preview draws its prototype's default art."
    );
}

#[test]
fn a_turned_view_picks_the_tile_drawn_under_the_pointer() {
    let loaded = load(&Fixture::new(chair(facing()))).unwrap();
    for rotation in 0..4 {
        let view = loaded.view(rotation);
        let prepared = loaded.prepared_view(&view);
        for y in 4..8 {
            for x in 4..8 {
                #[allow(clippy::cast_precision_loss)]
                let [sx, sy] = screen(&view, [x as f64 + 0.5, y as f64 + 0.5], rotation);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let picked = prepared
                    .pick(1, sx as u32, sy as u32, true)
                    .unwrap()
                    .unwrap();
                let SelectionKey::Cell { x: px, y: py, .. } = picked else {
                    panic!("not a cell");
                };
                assert_eq!([px, py], [x, y], "turn {rotation}");
            }
        }
    }
}

#[test]
fn a_turned_view_places_objects_and_footprints_on_their_turned_tiles() {
    // A footprint of 3 x 1 from (5, 5): its art stands on the front corner
    // of the tiles it covers, which turns with them.
    let mut fixture = Fixture::new(json!({"proto": "chair", "resource": "chair",
        "anchor": "standing", "footprint": [3, 1]}))
    .object("bench", "chair", [5, 5], None)
    .object("lone", "tower", [4, 7], None);
    fixture.bounds = [3, 3, 6, 6];
    let loaded = load(&fixture).unwrap();
    for rotation in 0..4 {
        let view = loaded.view(rotation);
        let prepared = loaded.prepared_view(&view);
        // The covered tiles' corner nearest the viewer: the turned point
        // with the largest screen y.
        let front = |tiles: [[i64; 2]; 2]| {
            let corners = (tiles[0][0]..=tiles[1][0] + 1)
                .flat_map(|x| (tiles[0][1]..=tiles[1][1] + 1).map(move |y| [x, y]));
            #[allow(clippy::cast_precision_loss)]
            corners
                .map(|[x, y]| screen(&view, [x as f64, y as f64], rotation))
                .fold([0.0, f64::NEG_INFINITY], |best, p| {
                    if p[1] > best[1] { p } else { best }
                })
        };
        for (index, (object, tiles)) in [("bench", [[5, 5], [7, 5]]), ("lone", [[4, 7], [4, 7]])]
            .into_iter()
            .enumerate()
        {
            let [left, _, right, bottom] = rect(&prepared, object);
            let [fx, fy] = front(tiles);
            assert_eq!(
                f64::from(left + right) / 2.0,
                fx,
                "object {index} turn {rotation}"
            );
            // Standing art's foot is lifted half a pixel (ADR 0021).
            assert!(
                (f64::from(bottom) - (fy - 0.5)).abs() <= 0.5,
                "object {index} turn {rotation}"
            );
        }
    }
}

#[test]
fn a_turned_view_culls_by_what_it_draws_from_the_new_side() {
    // Tall art just in front of the view's front corner reaches up into
    // the view; behind its back corner it reaches away. Turning the view
    // by a half turn swaps the two.
    let fixture = Fixture::new(chair(facing()))
        .object("front", "tower", [8, 8], None)
        .object("back", "tower", [2, 2], None);
    let loaded = load(&fixture).unwrap();
    let still = loaded.prepared(0);
    assert!(id_of(&still, "front").is_some());
    assert!(id_of(&still, "back").is_none());
    let half = loaded.prepared(2);
    assert!(id_of(&half, "front").is_none());
    assert!(id_of(&half, "back").is_some());
    // A quarter turn puts the view's front corner at plane (3, 8)'s side.
    let quarter = load(
        &Fixture::new(chair(facing()))
            .object("left", "tower", [3, 8], None)
            .object("right", "tower", [8, 3], None),
    )
    .unwrap();
    let one = quarter.prepared(1);
    assert!(id_of(&one, "right").is_some());
    assert!(id_of(&one, "left").is_none());
    let three = quarter.prepared(3);
    assert!(id_of(&three, "left").is_some());
    assert!(id_of(&three, "right").is_none());
}

#[test]
fn a_turned_view_draws_flat_ground_first_and_bends_turned_heights() {
    // Wide standing art keeps every pixel of its rectangle under each
    // turn: flat ground on the next diagonal draws first.
    let mut fixture = Fixture::new(chair(facing())).object("wall", "tower", [5, 5], None);
    fixture.arts[5] = Art("tower", (64, 32), TALL);
    let loaded = load(&fixture).unwrap();
    for rotation in 0..4 {
        let prepared = loaded.prepared(rotation);
        let [left, top, right, bottom] = rect(&prepared, "wall");
        let pixels = frame(&prepared);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        for y in (top as u32)..(bottom as u32) {
            for x in (left as u32)..(right as u32) {
                let at = (y as usize * WIDTH as usize + x as usize) * 4;
                assert_eq!(&pixels[at..at + 4], &TALL, "({x}, {y}) turn {rotation}");
            }
        }
    }
    // A raised tile is picked where its turned position is drawn, lifted
    // by its height (1 pixel per unit).
    let mut raised = Fixture::new(chair(facing()));
    let rows: Vec<Value> = (0..32)
        .map(|y| {
            Value::from(
                (0..32)
                    .map(|x| if [x, y] == [6, 5] { 8 } else { 0 })
                    .collect::<Vec<i64>>(),
            )
        })
        .collect();
    raised.height = json!({"rows": rows});
    let loaded = load(&raised).unwrap();
    for rotation in 0..4 {
        let view = loaded.view(rotation);
        let prepared = loaded.prepared_view(&view);
        let [sx, sy] = screen(&view, [6.5, 5.5], rotation);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let picked = prepared
            .pick(1, sx as u32, (sy - 8.0) as u32, true)
            .unwrap()
            .unwrap();
        assert!(
            matches!(picked, SelectionKey::Cell { x: 6, y: 5, .. }),
            "turn {rotation}: {picked:?}"
        );
    }
}

#[test]
fn an_unturned_view_is_the_view_as_before_and_turns_are_bounded() {
    let fixture = Fixture::new(chair(facing()))
        .object("north", "chair", [5, 5], Some("n"))
        .object("tower", "tower", [6, 7], None);
    let loaded = load(&fixture).unwrap();
    let before = loaded.prepared(0);
    // The same scene as a view built without the field ever being set.
    let plain = loaded.prepared_view(&loaded.catalog.default_view(&loaded.world, WIDTH, HEIGHT, 1));
    assert_eq!(before.scene, plain.scene);
    // Turned views draw something else; a top-down view cannot turn, and
    // a turn past 3 is refused.
    assert_ne!(loaded.prepared(1).scene, before.scene);
    let bad = loaded.view(4);
    assert!(
        prepare(
            &loaded.world,
            &loaded.catalog,
            &loaded.cache,
            &bad,
            PreviewLimits::default()
        )
        .is_err()
    );
    let mut top_down = Fixture::new(chair(facing()));
    top_down.projection = json!({"kind": "top_down", "tile_size": 32});
    top_down.arts[0] = Art("grass", (32, 32), GRASS);
    let flat = load(&top_down).unwrap();
    let error = prepare(
        &flat.world,
        &flat.catalog,
        &flat.cache,
        &flat.view(1),
        PreviewLimits::default(),
    )
    .err()
    .unwrap();
    assert!(error.0.contains("only an isometric view"), "{error}");
}

#[test]
fn an_axis_pair_swaps_on_every_quarter_turn() {
    // Owner decision, 2026-12-14: a clockwise `order` of exactly two values
    // swaps on every quarter turn.
    let fixture = Fixture::new(chair(json!({"field": "facing",
        "resources": {"n": "chair_n", "e": "chair_e"}, "order": ["n", "e"]})))
    .object("ns", "chair", [5, 5], Some("n"))
    .object("ew", "chair", [6, 5], Some("e"));
    let loaded = load(&fixture).unwrap();
    let member = loaded.catalog.facing("chair").unwrap();
    assert!(member.turns_with_view());
    for (rotation, (ns, ew)) in
        (0..4).zip([(NORTH, EAST), (EAST, NORTH), (NORTH, EAST), (EAST, NORTH)])
    {
        let prepared = loaded.prepared(rotation);
        assert_eq!(color_of(&prepared, "ns"), ns, "turn {rotation}");
        assert_eq!(color_of(&prepared, "ew"), ew, "turn {rotation}");
        assert_eq!(
            member.shown("n", rotation),
            if rotation % 2 == 0 { "n" } else { "e" }
        );
    }
    // A value not in the pair, or a 3-value order, stays put.
    assert_eq!(member.shown("s", 1), "s");
    assert!(member.unmapped_in_order().is_empty());
    let four = load(&Fixture::new(chair(facing()))).unwrap();
    assert_eq!(
        four.catalog.facing("chair").unwrap().unmapped_in_order(),
        ["w"]
    );
    // An axis pair with only one value mapped: lint's gap is the other.
    let gap = load(&Fixture::new(chair(json!({"field": "facing",
        "resources": {"n": "chair_n"}, "order": ["n", "w"]}))))
    .unwrap();
    assert_eq!(
        gap.catalog.facing("chair").unwrap().unmapped_in_order(),
        ["w"]
    );
    // A mapped value missing from `order` may still be placed.
    let partial = load(&Fixture::new(chair(json!({"field": "facing",
        "resources": {"n": "chair_n", "e": "chair_e", "s": "chair_s"}, "order": ["n", "e"]}))))
    .unwrap();
    let member = partial.catalog.facing("chair").unwrap();
    assert!(member.offers("s") && member.offers("n") && !member.offers("w"));
}

/// Whether every footprint that meets the view is drawn under each turn:
/// a footprint of 1 x 6, then one of 6 x 1 (each alone in its catalog, so
/// the scan's sides are its own), at every head tile around a view far
/// from the chunk's edges.
#[test]
fn a_turned_view_draws_every_footprint_that_meets_it() {
    for [w, h] in [[1_i64, 6], [6, 1]] {
        let mut fixture = Fixture::new(json!({"proto": "chair", "resource": "chair",
            "anchor": "standing", "footprint": [w, h]}));
        // No tall art: the scan reaches only as far as the footprint needs.
        fixture.prototypes.retain(|entry| entry["proto"] != "tower");
        fixture.bounds = [12, 12, 4, 4];
        let mut expected = Vec::new();
        for x in 2..22 {
            for y in 2..22 {
                let uid = format!("chair_{x}_{y}");
                fixture = fixture.object(&uid, "chair", [x, y], None);
                if x < 16 && x + w > 12 && y < 16 && y + h > 12 {
                    expected.push(uid);
                }
            }
        }
        // The reviewer's probe, moved with the view: 1 x 6 from (13, 9).
        if w == 1 {
            assert!(expected.contains(&"chair_13_9".to_owned()));
        }
        let loaded = load(&fixture).unwrap();
        for rotation in 0..4 {
            let prepared = loaded.prepared(rotation);
            let missing: Vec<&String> = expected
                .iter()
                .filter(|uid| id_of(&prepared, uid).is_none())
                .collect();
            assert!(
                missing.is_empty(),
                "{w} x {h}, turn {rotation}: {missing:?}"
            );
        }
    }
}

#[test]
fn a_footprint_stands_at_its_head_tiles_height_in_every_turn() {
    // A 3 x 1 footprint from (5, 5); its head tile is 4 high and its far
    // tile 8. The renderer lifts art by the height of the head it is
    // given, which a turn makes another corner: the art still stands 4
    // high in every turn.
    let mut fixture = Fixture::new(json!({"proto": "chair", "resource": "chair",
        "anchor": "standing", "footprint": [3, 1]}))
    .object("bench", "chair", [5, 5], None);
    let rows: Vec<Value> = (0..32)
        .map(|y| {
            Value::from(
                (0..32)
                    .map(|x| match [x, y] {
                        [5, 5] => 4,
                        [7, 5] => 8,
                        _ => 0,
                    })
                    .collect::<Vec<i64>>(),
            )
        })
        .collect();
    fixture.height = json!({"rows": rows});
    let loaded = load(&fixture).unwrap();
    for rotation in 0..4 {
        let view = loaded.view(rotation);
        let prepared = loaded.prepared_view(&view);
        let corners = (5..=8).flat_map(|x| (5..=6).map(move |y| [x, y]));
        let [fx, fy] = corners
            .map(|[x, y]: [i32; 2]| screen(&view, [f64::from(x), f64::from(y)], rotation))
            .fold([0.0, f64::NEG_INFINITY], |best, p| {
                if p[1] > best[1] { p } else { best }
            });
        let [left, _, right, bottom] = rect(&prepared, "bench");
        assert_eq!(f64::from(f32::midpoint(left, right)), fx, "turn {rotation}");
        assert!(
            (f64::from(bottom) - (fy - 0.5 - 4.0)).abs() <= 0.5,
            "turn {rotation}: {bottom} against {fy}"
        );
    }
}

#[test]
fn ghosts_of_derived_tiles_land_on_their_turned_tiles() {
    let loaded = load(&Fixture::new(chair(facing()))).unwrap();
    for rotation in 0..4 {
        let prepared = loaded.prepared(rotation);
        let ghosts = prepared
            .ghost_quads(
                &loaded.world,
                &loaded.catalog,
                &loaded.cache,
                &[("floor", [5, 6], "grass")],
                [1.0, 1.0, 1.0, 0.5],
            )
            .unwrap();
        let id = prepared
            .cell_picks
            .iter()
            .find_map(|(id, key)| {
                matches!(key, SelectionKey::Cell { x: 5, y: 6, .. }).then_some(*id)
            })
            .unwrap();
        let cell = prepared
            .cell_scene
            .quads()
            .iter()
            .find(|quad| quad.semantic_id == id)
            .unwrap();
        let centre = |positions: &[[f32; 2]; 4]| {
            positions
                .iter()
                .fold([0.0, 0.0], |[a, b], [x, y]| [a + x / 4.0, b + y / 4.0])
        };
        assert_eq!(ghosts.len(), 1);
        assert_eq!(
            centre(&ghosts[0].positions),
            centre(&cell.positions),
            "turn {rotation}"
        );
    }
}

#[test]
fn the_bend_limit_judges_facing_art_too() {
    let mut fixture = Fixture::new(chair(facing()));
    fixture.arts.push(Art("rug", (32, 16), GRASS));
    fixture.arts.push(Art("rug_tall", (32, 48), GRASS));
    fixture.prototypes.push(
        json!({"proto": "rug", "resource": "rug", "anchor": "ground",
        "facing": {"field": "facing", "resources": {"e": "rug_tall"}}}),
    );
    let loaded = load(&fixture).unwrap();
    let limit = tilewright_editor_preview::bend_limit(
        &loaded.world,
        &loaded.catalog,
        &loaded.cache,
        2048,
        PreviewLimits::default(),
    )
    .unwrap();
    assert_eq!((limit.width, limit.height), (32, 48));
    assert_eq!(limit.resources, ["rug_tall"]);
}

#[test]
fn footprints_reaching_past_the_height_field_stand_at_their_heads_height() {
    // 3 x 1 footprints from (2, 5) and (7, 5) beside the view [4, 4, 4, 4],
    // whose height field is x 3 to 8: each has a tile outside the field,
    // and a turn makes the head the renderer is given a tile inside or
    // outside it. Each stands at its own head tile's height in every turn.
    let mut fixture = Fixture::new(json!({"proto": "chair", "resource": "chair",
        "anchor": "standing", "footprint": [3, 1]}))
    .object("west", "chair", [2, 5], None)
    .object("east", "chair", [7, 5], None);
    let height = |x: i64, y: i64| match [x, y] {
        [2, 5] => 3,
        [3, 5] => 5,
        [4, 5] => 7,
        [7, 5] => 2,
        [8, 5] => 6,
        [9, 5] => 10,
        _ => 0,
    };
    let rows: Vec<Value> = (0..32)
        .map(|y| Value::from((0..32).map(|x| height(x, y)).collect::<Vec<i64>>()))
        .collect();
    fixture.height = json!({"rows": rows});
    let loaded = load(&fixture).unwrap();
    for rotation in 0..4 {
        let view = loaded.view(rotation);
        let prepared = loaded.prepared_view(&view);
        for (object, head) in [("west", [2_i32, 5]), ("east", [7, 5])] {
            let corners =
                (head[0]..=head[0] + 3).flat_map(|x| (head[1]..=head[1] + 1).map(move |y| [x, y]));
            let [fx, fy] = corners
                .map(|[x, y]: [i32; 2]| screen(&view, [f64::from(x), f64::from(y)], rotation))
                .fold([0.0, f64::NEG_INFINITY], |best, p| {
                    if p[1] > best[1] { p } else { best }
                });
            let lift =
                f64::from(i32::try_from(height(i64::from(head[0]), i64::from(head[1]))).unwrap());
            let [art_left, _, art_right, art_bottom] = rect(&prepared, object);
            assert_eq!(
                f64::from(f32::midpoint(art_left, art_right)),
                fx,
                "{object} turn {rotation}"
            );
            assert!(
                (f64::from(art_bottom) - (fy - 0.5 - lift)).abs() <= 0.5,
                "{object} turn {rotation}: {art_bottom} against {fy} - {lift}"
            );
        }
    }
}
