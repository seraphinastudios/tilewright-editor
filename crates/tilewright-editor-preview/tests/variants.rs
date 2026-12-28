// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Looks (ADR 0025): a prototype entry's `variants` member, read strictly;
//! the art of the variant World picks for an object; the entry's own art
//! and its finding for a variant without art; and the ghost of an object
//! that is not placed yet, drawn as preparing the view with it would.
#![allow(clippy::float_cmp)]

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fmt::Write, fs, path::Path};
use tilewright_editor_preview::{
    GhostError, Ghosted, PreparedPreview, PreviewCatalog, PreviewLimits, SelectionKey, ViewSpec,
    loader, prepare, render_scene,
};
use tilewright_render_api::{BackendPreference, TargetDescriptor, TargetKind};
use tilewright_render_testkit::ReferenceRenderer;
use tilewright_scene::{Quad, SceneBundle, SemanticId};
use tilewright_source::{FieldValue, Object, SourceRoot, VariantChoice, World};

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
const YOUNG: [u8; 4] = [30, 40, 220, 255];
const OLD: [u8; 4] = [220, 30, 40, 255];
const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;

/// A resource of the test world: id, size and colour.
struct Art(&'static str, (u32, u32), [u8; 4]);

/// The test world: an isometric 32 x 16 plane `main`, ground layer `floor`
/// of `grass` and render layer `item`. The prototype `pine` has the
/// variants `young` (blue), `old` (red) and `bare` (no art, so grey as the
/// entry), the mix `default` of the first two and the mix `grove` of `old`
/// alone.
struct Fixture {
    arts: Vec<Art>,
    prototypes: Vec<Value>,
    objects: Vec<Value>,
    layer: i32,
    heights: Value,
}

#[allow(clippy::needless_pass_by_value)]
fn pine(variants: Value) -> Value {
    json!({"proto": "pine", "resource": "pine", "anchor": "standing", "variants": variants})
}
fn variants() -> Value {
    json!({"resources": {"young": "pine_young", "old": "pine_old"}})
}

impl Fixture {
    fn new(pine_entry: Value) -> Self {
        Self {
            arts: vec![
                Art("grass", (32, 16), GRASS),
                Art("pine", (16, 32), GREY),
                Art("pine_young", (16, 32), YOUNG),
                Art("pine_old", (16, 32), OLD),
            ],
            prototypes: vec![
                json!({"proto": "grass", "resource": "grass", "anchor": "ground"}),
                pine_entry,
            ],
            objects: Vec::new(),
            layer: 0,
            heights: json!({"fill": 0}),
        }
    }
    /// A pine with `look`: members of the object, such as its `mix`.
    #[allow(clippy::needless_pass_by_value)]
    fn pine(mut self, uid: &str, at: [i64; 2], look: Value) -> Self {
        let mut object = json!({"uid": uid, "at": at, "proto": "pine", "layer": "item"});
        for (name, value) in look.as_object().unwrap() {
            object[name] = value.clone();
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
            &json!({"format":"tilewright.profile/1","id":"variants.test","version":"1",
                "projection":{"kind":"isometric","tile_width":32,"tile_height":16},"render_layers":["floor","item"],"layer_height":40,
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
                "facing": {"type": "string", "values": ["n", "e"]},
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
        let chunk = json!({"format":"tilewright.chunk/1","plane":"main","layer":self.layer,"chunk":[0,0],
            "terrain":{"floor":{"palette":{"g":"grass"},"fill":"g"},"height":self.heights},
            "objects":self.objects});
        put(
            root,
            &format!("planes/main/layers/{}/0_0.jsonc", self.layer),
            &chunk.to_string(),
        );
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
            let mut definition =
                json!({"format":"tilewright.def/1","type":"proto","id":proto,"fields":{}});
            if proto == "pine" {
                definition["variants"] = json!({"young": {}, "old": {}, "bare": {}});
                definition["mixes"] = json!({
                    "default": {"seed": 5, "of": [
                        {"variant": "young", "weight": 1}, {"variant": "old", "weight": 1}]},
                    "grove": {"seed": 5, "of": [{"variant": "old", "weight": 1}]}
                });
            }
            put(
                root,
                &format!("defs/proto/{proto}.jsonc"),
                &definition.to_string(),
            );
        }
        let catalog = json!({"format":"tilewright.editor-preview/1","profile":{"id":"variants.test","version":"1"},
            "view":{"plane":"main","layer":self.layer,"bounds":[2,2,8,8]},"presentation":"schematic",
            "resources":resources,"prototypes":self.prototypes,
            "editing":{"movable_uids":[],"terrain":[],"fields":[]}});
        put(root, "preview.jsonc", &catalog.to_string());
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
    let (catalog, cache) =
        loader::load(&root, &world, PreviewLimits::default()).map_err(|e| e.0)?;
    Ok(Loaded {
        dir,
        world,
        catalog,
        cache,
    })
}
impl Loaded {
    fn view(&self) -> ViewSpec {
        self.catalog.default_view(&self.world, WIDTH, HEIGHT, 1)
    }
    fn prepared(&self) -> PreparedPreview {
        prepare(
            &self.world,
            &self.catalog,
            &self.cache,
            &self.view(),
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
    drawn(prepared, &prepared.scene)
}
/// `scene` drawn with the art `prepared` serves.
fn drawn(prepared: &PreparedPreview, scene: &SceneBundle) -> Vec<u8> {
    let mut renderer = ReferenceRenderer::new(TargetDescriptor {
        kind: TargetKind::Offscreen,
        width: WIDTH,
        height: HEIGHT,
        backend: BackendPreference::Automatic,
    })
    .unwrap();
    render_scene(&mut renderer, scene, prepared.resources.clone())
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

/// The variant World says `uid` has where it stands, on `layer`.
fn picked(loaded: &Loaded, uid: &str, layer: i32, at: [i64; 2]) -> String {
    let object = loaded.world.object(uid).unwrap();
    let variant = loaded.world.object_variant(object, layer, at).unwrap();
    variant.id.clone()
}

#[test]
fn the_variants_member_reads_strictly() {
    let loaded = load(&Fixture::new(pine(variants()))).unwrap();
    let member = loaded.catalog.variant_art("pine").unwrap();
    assert_eq!(member.resources["old"], "pine_old");
    assert!(member.has_art("young") && !member.has_art("bare"));
    assert!(loaded.catalog.variant_art("grass").is_none());

    for bad in [
        json!("old"),
        json!({}),
        json!({"resources": {}}),
        json!({"resources": {"old": "pine_old"}, "extra": 1}),
        // A variant the World's prototype does not have.
        json!({"resources": {"ancient": "pine_old"}}),
        json!({"resources": {"old": "missing"}}),
        json!({"resources": {"old": 3}}),
    ] {
        let error = refusal(&Fixture::new(pine(bad.clone())));
        assert!(error.contains("prototype pine: variants"), "{bad}: {error}");
    }
    // A prototype without variants, and an entry with a facing as well.
    let mut fixture = Fixture::new(pine(variants()));
    fixture.prototypes[0]["variants"] = json!({"resources": {"old": "grass"}});
    assert!(refusal(&fixture).contains("prototype grass: variants"));
    let mut fixture = Fixture::new(pine(variants()));
    fixture.prototypes[1]["facing"] = json!({"field": "facing", "resources": {"n": "pine_old"}});
    assert!(refusal(&fixture).contains("prototype pine"));
}

#[test]
fn an_object_draws_the_art_of_the_variant_world_picks() {
    let mut fixture = Fixture::new(pine(variants()))
        .pine("grove", [2, 6], json!({"mix": "grove"}))
        .pine("young", [7, 6], json!({"variant": "young"}))
        .pine("bare", [4, 7], json!({"variant": "bare"}));
    let row: Vec<(String, [i64; 2])> = (2..8).map(|x| (format!("row_{x}"), [x, 4])).collect();
    for (uid, at) in &row {
        fixture = fixture.pine(uid, *at, json!({}));
    }
    let loaded = load(&fixture).unwrap();
    let prepared = loaded.prepared();
    assert_eq!(color_of(&prepared, "grove"), OLD);
    assert_eq!(color_of(&prepared, "young"), YOUNG);
    assert_eq!(color_of(&prepared, "bare"), GREY);
    let mut seen = BTreeSet::new();
    for (uid, at) in &row {
        let variant = picked(&loaded, uid, 0, *at);
        let expected = if variant == "old" { OLD } else { YOUNG };
        assert_eq!(color_of(&prepared, uid), expected, "{at:?}");
        seen.insert(variant);
    }
    // Both kinds stand in the row, or it shows nothing about the mix.
    assert_eq!(seen.len(), 2);
    // The one variant without art is found, once.
    assert_eq!(
        codes(&prepared)
            .iter()
            .filter(|code| **code == "preview.variant-default")
            .count(),
        1
    );
    let message = finding(&prepared, "preview.variant-default").unwrap();
    assert!(message.starts_with("1 placed object"), "{message}");
}

#[test]
fn a_catalog_without_the_member_draws_every_variant_alike() {
    let mut entry = pine(variants());
    entry.as_object_mut().unwrap().remove("variants");
    let loaded = load(&Fixture::new(entry).pine("old", [4, 4], json!({"variant": "old"}))).unwrap();
    let prepared = loaded.prepared();
    assert_eq!(color_of(&prepared, "old"), GREY);
    // The catalog does not show variants at all, so none is missing.
    assert!(finding(&prepared, "preview.variant-default").is_none());
}

/// A pine as an edit would place it.
fn unplaced(look: Option<VariantChoice>) -> Object {
    Object {
        uid: None,
        at: None,
        proto: "pine".into(),
        variant: look,
        layer: Some("item".into()),
        sub_layer: 0,
        z: 0,
        fields: Vec::new(),
        portal: None,
        inventory: Vec::new(),
        custom: None,
    }
}
/// A mix picks by layer too.
#[test]
fn an_object_above_the_ground_layer_draws_the_variant_of_its_own_layer() {
    let mut fixture = Fixture::new(pine(variants()));
    fixture.layer = 1;
    let row: Vec<(String, [i64; 2])> = (2..8).map(|x| (format!("row_{x}"), [x, 4])).collect();
    for (uid, at) in &row {
        fixture = fixture.pine(uid, *at, json!({}));
    }
    let loaded = load(&fixture).unwrap();
    let prepared = loaded.prepared();
    let mut differ = 0;
    for (uid, at) in &row {
        let variant = picked(&loaded, uid, 1, *at);
        let expected = if variant == "old" { OLD } else { YOUNG };
        assert_eq!(color_of(&prepared, uid), expected, "{at:?}");
        differ += usize::from(variant != picked(&loaded, uid, 0, *at));
    }
    assert!(differ > 0, "no tile tells the layers apart");
}

fn ghosts(
    loaded: &Loaded,
    prepared: &PreparedPreview,
    objects: &[(Object, [i64; 2])],
) -> Result<Vec<Quad>, String> {
    ghosted(loaded, prepared, objects).map(|ghosted| ghosted.ghosts().copied().collect())
}
fn ghosted(
    loaded: &Loaded,
    prepared: &PreparedPreview,
    objects: &[(Object, [i64; 2])],
) -> Result<Ghosted, String> {
    prepared
        .object_ghosts(
            &SourceRoot::new(loaded.dir.path()),
            &loaded.world,
            &loaded.catalog,
            &loaded.cache,
            &loaded.view(),
            objects,
            [1.0, 1.0, 1.0, 0.5],
            PreviewLimits::default(),
        )
        .map_err(|error| error.to_string())
}

#[test]
fn a_ghost_is_the_object_as_it_would_be_placed() {
    // One pine in view, so neither variant's art is loaded for the rest.
    let empty = load(&Fixture::new(pine(variants()))).unwrap();
    let prepared = empty.prepared();
    let old = || Some(VariantChoice::Variant("old".into()));
    let grove = || Some(VariantChoice::Mix("grove".into()));
    let young = || Some(VariantChoice::Variant("young".into()));
    for (look, members) in [
        (None, json!({})),
        (old(), json!({"variant": "old"})),
        (young(), json!({"variant": "young"})),
        (grove(), json!({"mix": "grove"})),
    ] {
        for at in [[3, 3], [5, 4], [6, 7]] {
            let ghost = ghosts(&empty, &prepared, &[(unplaced(look.clone()), at)]).unwrap();
            assert_eq!(ghost.len(), 1);
            let ghost = ghost[0];
            assert!(!ghost.pickable);
            assert_eq!(ghost.color, [1.0, 1.0, 1.0, 0.5]);
            // The same object, placed.
            let placed =
                load(&Fixture::new(pine(variants())).pine("it", at, members.clone())).unwrap();
            let after = placed.prepared();
            let id = id_of(&after, "it").unwrap();
            let real = after
                .scene
                .quads()
                .iter()
                .find(|quad| quad.semantic_id == id)
                .unwrap();
            assert_eq!(ghost.positions, real.positions, "{at:?}");
            assert_eq!(ghost.resource_id, real.resource_id, "{at:?} {members}");
        }
    }
}

/// Over a layer and heights of its own, in every turn of the view, for a
/// look, a facing and a footprint: what covers the ghost and what it covers,
/// every pixel included, is what placing the object gives.
#[test]
fn a_view_with_a_ghost_is_the_view_with_the_object_placed() {
    let mut fixture = Fixture::new(pine(variants()));
    fixture.layer = 1;
    let mut rows = vec![vec![0; 32]; 32];
    (rows[5][6], rows[6][5], rows[4][4], rows[7][7]) = (8, 16, 4, -6);
    fixture.heights = json!({"rows": rows});
    for (index, id) in ["post_n", "post_e", "long"].into_iter().enumerate() {
        let shade = u8::try_from(index).unwrap() * 60;
        fixture.arts.push(Art(id, (20, 30), [250, shade, 9, 255]));
    }
    fixture.prototypes.extend([
        json!({"proto": "post", "resource": "post_n", "anchor": "standing", "facing": {
            "field": "facing", "order": ["n", "e"], "resources": {"n": "post_n", "e": "post_e"}}}),
        json!({"proto": "long", "resource": "long", "anchor": "standing", "footprint": [1, 2]}),
    ]);
    // Some stand after the hovered tiles in the chunk's list, some before.
    let young = || json!({"variant": "young"});
    let mut fixture = fixture
        .pine("b", [4, 5], young())
        .pine("c", [6, 6], young())
        .pine("d", [5, 5], young())
        .pine("e", [5, 4], young())
        .pine("a", [5, 6], young());
    let before = load(&fixture).unwrap();
    let post = |facing: &str| Object {
        proto: "post".into(),
        fields: vec![("facing".into(), FieldValue::String(facing.into()))],
        ..unplaced(None)
    };
    let long = Object {
        proto: "long".into(),
        ..unplaced(None)
    };
    let old = unplaced(Some(VariantChoice::Variant("old".into())));
    for (object, members) in [
        (old, json!({"proto": "pine", "variant": "old"})),
        (
            post("e"),
            json!({"proto": "post", "fields": {"facing": "e"}}),
        ),
        (long, json!({"proto": "long"})),
        (unplaced(None), json!({"proto": "pine"})),
    ] {
        for at in [[4, 5], [5, 5], [5, 3], [6, 4]] {
            // As an insert does: after the last object of the tile, or last.
            let mut placed = json!({"uid": "it", "at": at, "layer": "item"});
            for (name, value) in members.as_object().unwrap() {
                placed[name] = value.clone();
            }
            let list = &mut fixture.objects;
            let here = |listed: &Value| listed["at"] == json!(at);
            let index = list.iter().rposition(here).map_or(list.len(), |i| i + 1);
            list.insert(index, placed);
            let after = load(&fixture).unwrap();
            fixture.objects.remove(index);
            for rotation in 0..4 {
                let turned = |loaded: &Loaded| {
                    let mut view = loaded.view();
                    view.rotation = rotation;
                    let limits = PreviewLimits::default();
                    let prepared =
                        prepare(&loaded.world, &loaded.catalog, &loaded.cache, &view, limits);
                    (prepared.unwrap(), view)
                };
                let (own, view) = turned(&before);
                let (real, _) = turned(&after);
                let ghosted = own
                    .object_ghosts(
                        &SourceRoot::new(before.dir.path()),
                        &before.world,
                        &before.catalog,
                        &before.cache,
                        &view,
                        &[(object.clone(), at)],
                        [1.0; 4],
                        PreviewLimits::default(),
                    )
                    .unwrap();
                let case = format!("{members} at {at:?} turned {rotation}");
                let listed = |scene: &SceneBundle| -> Vec<_> {
                    let quads = scene.quads().iter();
                    quads
                        .map(|q| (q.positions, q.uvs, q.resource_id, q.part))
                        .collect()
                };
                assert_eq!(listed(&ghosted.scene), listed(&real.scene), "{case}");
                assert_eq!(ghosted.ghosts().count(), 1);
                assert!(drawn(&own, &ghosted.scene) == frame(&real), "{case}");
                // An overlay stays right after the quad it was after.
                let slot = |quad: &Quad| (quad.depth, quad.painter_order);
                let moved = ghosted.over(own.scene.quads());
                for (old, new) in own.scene.quads().iter().zip(&moved) {
                    let same =
                        |quad: &&Quad| (quad.semantic_id, quad.part) == (old.semantic_id, old.part);
                    let there = ghosted.scene.quads().iter().find(same).unwrap();
                    assert_eq!(slot(new), slot(there), "{case}");
                }
                let mut above = *own.scene.quads().last().unwrap();
                above.painter_order += 1;
                let top = slot(ghosted.scene.quads().last().unwrap());
                assert!(slot(&ghosted.over(&[above])[0]) > top, "{case}");
            }
        }
    }
}

#[test]
fn ghosts_take_their_place_among_what_stands_there() {
    let loaded = load(&Fixture::new(pine(variants())).pine("front", [6, 6], json!({}))).unwrap();
    let prepared = loaded.prepared();
    let id = id_of(&prepared, "front").unwrap();
    let front = prepared
        .scene
        .quads()
        .iter()
        .find(|quad| quad.semantic_id == id)
        .unwrap();
    let place = |quad: &Quad| (quad.depth, quad.painter_order);
    let made = ghosts(
        &loaded,
        &prepared,
        &[(unplaced(None), [5, 5]), (unplaced(None), [7, 7])],
    )
    .unwrap();
    assert_eq!(made.len(), 2);
    assert!(place(&made[0]) < place(front));
    assert!(place(&made[1]) >= place(front));
    // None at all is no error; a view of another frame is.
    assert!(ghosts(&loaded, &prepared, &[]).unwrap().is_empty());
    let mut other = loaded.prepared();
    other.frame_revision += 1;
    assert!(ghosts(&loaded, &other, &[(unplaced(None), [5, 5])]).is_err());
    let grid = Object {
        proto: "nothing".into(),
        ..unplaced(None)
    };
    assert!(ghosts(&loaded, &prepared, &[(grid, [5, 5])]).is_err());
}

/// Art that finds no room beside the view's is not called broken.
#[test]
fn a_ghost_without_room_for_its_art_is_told_from_one_without_art() {
    let loaded = load(&Fixture::new(pine(variants()))).unwrap();
    let prepared = loaded.prepared();
    let root = SourceRoot::new(loaded.dir.path());
    let full = PreviewLimits {
        maximum_total_resource_bytes: 1,
        ..PreviewLimits::default()
    };
    // Nothing is loaded yet: the art does not fit all at once.
    let (_, cache) = loader::load(&root, &loaded.world, full).unwrap();
    let why = |object: Object, limits: PreviewLimits| {
        let ghosted = prepared.object_ghosts(
            &root,
            &loaded.world,
            &loaded.catalog,
            &cache,
            &loaded.view(),
            &[(object, [5, 5])],
            [1.0; 4],
            limits,
        );
        ghosted.err()
    };
    let old = || unplaced(Some(VariantChoice::Variant("old".into())));
    let nothing = Object {
        proto: "nothing".into(),
        ..unplaced(None)
    };
    assert!(matches!(why(old(), full), Some(GhostError::Room(_))));
    assert!(matches!(why(nothing, full), Some(GhostError::Art(_))));
    assert_eq!(why(old(), PreviewLimits::default()), None);
}
